"""Split a structure into build regions that each fit in N shulker boxes.

Approach (see README for the full discussion):

1. **Guillotine partition into disjoint boxes.** The schematic's bounding box
   is cut recursively by axis-aligned planes. Every region is therefore a box
   (what Litematica sub-regions are), regions never overlap, and their union
   is the whole bounding box: exact reconstruction holds by construction.

2. **Choosing a cut.** For a box that needs more than ``capacity`` slots, every
   plane along X, Y and Z is evaluated at once from per-slice material
   histograms (cumulative sums -> exact slot cost of both sides for every cut,
   with the non-additive ``ceil(q / stack)`` recomputed on merged quantities).
   Each cut gets a score, lexicographic in spirit:

     score = BIG * (n_left + n_right)              # estimated regions (minimise)
           + w_balance * |load_left - load_right|  # even slot load per region
           + w_shape   * (shape_left + shape_right)# no thin strips / slivers
           + w_gap     * (gap_left + gap_right)    # no empty Y layers inside a region
           - y_bonus   * [cut is horizontal]       # mild preference for floors

   with ``n = ceil(slots / (capacity * fill))`` (or 1 if it already fits), a
   lower-bound-style estimate of how many regions a side will need.

3. **Merge pass.** Neighbouring leaves sharing a full face whose union still
   fits are merged (top-down estimates can over-split).

4. **Multi-start.** Steps 1-3 run for several ``fill`` targets; the result
   with fewest regions (then best quality) wins.

5. **Build order.** Region k never sits *below* a region built earlier with
   an overlapping footprint (topological order on "is below"), and among the
   buildable regions the closest to the previous one comes next.

Costs: each tree level touches every block once (NumPy bincount / cumsum), so
the whole thing is O(N log R) for N blocks and R regions, plus O(R^2) for the
small merge/order steps.
"""
from __future__ import annotations

import math
from dataclasses import dataclass, field

import numpy as np

from .materials import SHULKER_CAPACITY_SLOTS, BlockItemResolver, MaterialLine, bill_of_materials
from .structure import Box, Structure

_BIG = 1000.0


# --------------------------------------------------------------------------- materials table


@dataclass
class MaterialTable:
    """Per palette state: up to two (item, count) contributions."""
    item_ids: list[str]
    stack: np.ndarray        # (M,) int64
    st_item: np.ndarray      # (S, 2) int64, -1 = none
    st_cnt: np.ndarray       # (S, 2) int64

    @classmethod
    def build(cls, structure: Structure, resolver: BlockItemResolver) -> "MaterialTable":
        item_index: dict[str, int] = {}
        S = len(structure.palette)
        st_item = np.full((S, 2), -1, np.int64)
        st_cnt = np.zeros((S, 2), np.int64)
        for s, bs in enumerate(structure.palette):
            if s == 0:
                continue
            for k, (item, cnt) in enumerate(resolver.items_for_state(bs)[:2]):
                st_item[s, k] = item_index.setdefault(item, len(item_index))
                st_cnt[s, k] = cnt
        items = list(item_index)
        stack = np.array([resolver.stack_sizes.get_max_stack_size(i) for i in items] or [1], np.int64)
        return cls(items, stack, st_item, st_cnt)

    @property
    def n_items(self) -> int:
        return len(self.item_ids)

    def histogram(self, states: np.ndarray) -> np.ndarray:
        h = np.zeros(max(self.n_items, 1), np.int64)
        for k in (0, 1):
            it = self.st_item[states, k]
            ok = it >= 0
            if ok.any():
                h += np.bincount(it[ok], weights=self.st_cnt[states[ok], k],
                                 minlength=len(h)).astype(np.int64)
        return h

    def slots(self, hist: np.ndarray) -> int:
        return int(((hist + self.stack - 1) // self.stack).sum())

    def bill(self, hist: np.ndarray, stack_sizes) -> list[MaterialLine]:
        return bill_of_materials({self.item_ids[i]: int(q) for i, q in enumerate(hist) if q > 0}, stack_sizes)


# --------------------------------------------------------------------------- parameters / results


@dataclass
class PartitionParams:
    capacity: int = SHULKER_CAPACITY_SLOTS
    fill_targets: tuple[float, ...] = (0.98, 0.95, 0.92, 0.88)
    w_balance: float = 1.0
    w_shape: float = 1.0
    w_gap: float = 2.0
    y_bonus: float = 0.15
    max_span: int | None = None   # optional cap on a region's X and Z extent
    merge: bool = True


@dataclass
class Leaf:
    box: Box
    idx: np.ndarray          # indices of the blocks inside (into Structure arrays)
    hist: np.ndarray         # item quantities
    slots: int
    content: Box | None      # bounding box of the blocks actually present

    @property
    def block_count(self) -> int:
        return len(self.idx)


@dataclass
class PartitionResult:
    leaves: list[Leaf]       # in build order
    fill_target: float
    quality: float
    tried: list[tuple[float, int, float]] = field(default_factory=list)  # (fill, regions, quality)


# --------------------------------------------------------------------------- core


class Partitioner:
    def __init__(self, structure: Structure, table: MaterialTable, params: PartitionParams | None = None):
        self.s = structure
        self.t = table
        self.p = params or PartitionParams()
        if self.p.capacity < 2:
            raise ValueError("capacity must be >= 2 slots (a single block can cost 2 items)")

    # ---- public

    def run(self) -> PartitionResult:
        best: PartitionResult | None = None
        tried = []
        for fill in self.p.fill_targets:
            leaves = self._partition(fill)
            if self.p.merge:
                leaves = self._merge(leaves)
            q = self._quality(leaves)
            tried.append((fill, len(leaves), q))
            if best is None or (len(leaves), q) < (len(best.leaves), best.quality):
                best = PartitionResult(leaves, fill, q)
        assert best is not None
        best.leaves = order_for_building(best.leaves)
        best.tried = tried
        return best

    # ---- helpers

    def _fits(self, slots: int, dims) -> bool:
        if slots > self.p.capacity:
            return False
        ms = self.p.max_span
        return ms is None or (dims[0] <= ms and dims[2] <= ms)

    def _content_box(self, idx: np.ndarray) -> Box | None:
        if len(idx) == 0:
            return None
        p = self.s.pos[idx]
        return Box(tuple(int(v) for v in p.min(0)), tuple(int(v) + 1 for v in p.max(0)))

    def _leaf(self, box: Box, idx: np.ndarray) -> Leaf:
        hist = self.t.histogram(self.s.state[idx])
        return Leaf(box, idx, hist, self.t.slots(hist), self._content_box(idx))

    def _estimate(self, slots: np.ndarray, dims: np.ndarray, fill: float) -> np.ndarray:
        """Estimated number of regions needed for parts with given slots/dims."""
        cap = self.p.capacity
        n = np.where(slots <= cap, 1, np.ceil(slots / (cap * fill))).astype(np.int64)
        ms = self.p.max_span
        if ms is not None:
            span = np.ceil(dims[:, 0] / ms) * np.ceil(dims[:, 2] / ms)
            n = np.maximum(n, span.astype(np.int64))
        return np.maximum(n, 1)

    @staticmethod
    def _shape(dims: np.ndarray, n: np.ndarray) -> np.ndarray:
        """Penalty for elongated footprints, discounted by future splits."""
        dx = np.maximum(dims[:, 0], 1).astype(float)
        dz = np.maximum(dims[:, 2], 1).astype(float)
        ratio = np.maximum(dx, dz) / np.minimum(dx, dz)
        return np.log(np.maximum(1.0, ratio / n))

    # ---- recursive guillotine

    def _partition(self, fill: float) -> list[Leaf]:
        root_box = self.s.bounding_box()
        all_idx = np.arange(self.s.block_count)
        if len(all_idx) == 0:
            return []
        leaves: list[Leaf] = []
        stack = [(root_box, all_idx)]
        while stack:
            box, idx = stack.pop()
            if len(idx) == 0:
                continue
            leaf = self._leaf(box, idx)
            c = leaf.content
            if self._fits(leaf.slots, c.size):
                leaves.append(leaf)
                continue
            cut = self._best_cut(idx, leaf, fill)
            if cut is None:            # single block, cannot happen with capacity >= 2
                leaves.append(leaf)
                continue
            axis, at = cut
            b1, b2 = box.split(axis, at)
            mask = self.s.pos[idx, axis] < at
            stack.append((b2, idx[~mask]))
            stack.append((b1, idx[mask]))
        return leaves

    def _best_cut(self, idx: np.ndarray, leaf: Leaf, fill: float):
        pos = self.s.pos[idx]
        states = self.s.state[idx]
        cmin = pos.min(0)
        ext = pos.max(0) - cmin + 1
        rel = pos - cmin

        # Local item compression: only items present in this node.
        present = np.flatnonzero(leaf.hist)
        m = max(len(present), 1)
        remap = np.full(max(self.t.n_items, 1), -1, np.int64)
        remap[present] = np.arange(len(present))
        stack_sz = self.t.stack[present] if len(present) else np.ones(1, np.int64)
        unit_blk, unit_it, unit_w = [], [], []
        for k in (0, 1):
            it = self.t.st_item[states, k]
            ok = np.flatnonzero(it >= 0)
            unit_blk.append(ok)
            unit_it.append(remap[it[ok]])
            unit_w.append(self.t.st_cnt[states[ok], k])
        unit_blk = np.concatenate(unit_blk)
        unit_it = np.concatenate(unit_it)
        unit_w = np.concatenate(unit_w).astype(np.float64)

        best = None
        for a in (0, 1, 2):
            L = int(ext[a])
            if L < 2:
                continue
            sa = rel[:, a]
            counts = np.bincount(sa[unit_blk] * m + unit_it, weights=unit_w,
                                 minlength=L * m).reshape(L, m).astype(np.int64)
            cum = np.cumsum(counts, axis=0)
            pre = cum[:-1]
            suf = cum[-1] - pre
            Sp = ((pre + stack_sz - 1) // stack_sz).sum(1)
            Sq = ((suf + stack_sz - 1) // stack_sz).sum(1)

            # Content extents of both parts along every axis, and empty-layer gaps along Y.
            slice_occ = np.bincount(sa, minlength=L) > 0
            ar = np.arange(L)
            last_occ = np.maximum.accumulate(np.where(slice_occ, ar, -1))[:-1]          # prefix
            first_occ = np.minimum.accumulate(np.where(slice_occ, ar, L)[::-1])[::-1][1:]  # suffix
            dims_p = np.empty((L - 1, 3)); dims_q = np.empty((L - 1, 3))
            dims_p[:, a] = last_occ + 1
            dims_q[:, a] = L - first_occ
            gap_p = np.zeros(L - 1); gap_q = np.zeros(L - 1)
            if a == 1:
                occ_c = np.cumsum(slice_occ)
                gap_p = (dims_p[:, 1] - occ_c[:-1]) / dims_p[:, 1]
                gap_q = (dims_q[:, 1] - (occ_c[-1] - occ_c[:-1])) / dims_q[:, 1]
            for b in (0, 1, 2):
                if b == a:
                    continue
                Lb = int(ext[b])
                occ = np.bincount(sa * Lb + rel[:, b], minlength=L * Lb).reshape(L, Lb) > 0
                po = np.logical_or.accumulate(occ, axis=0)[:-1]
                so = np.logical_or.accumulate(occ[::-1], axis=0)[::-1][1:]
                for d, g, o in ((dims_p, gap_p, po), (dims_q, gap_q, so)):
                    first = o.argmax(1)
                    last = Lb - 1 - o[:, ::-1].argmax(1)
                    d[:, b] = last - first + 1
                    if b == 1:
                        g += (d[:, 1] - o.sum(1)) / d[:, 1]

            n_p = self._estimate(Sp, dims_p, fill)
            n_q = self._estimate(Sq, dims_q, fill)
            balance = np.abs(Sp / n_p - Sq / n_q) / self.p.capacity
            score = (_BIG * (n_p + n_q)
                     + self.p.w_balance * balance
                     + self.p.w_shape * (self._shape(dims_p, n_p) + self._shape(dims_q, n_q))
                     + self.p.w_gap * (gap_p + gap_q)
                     - (self.p.y_bonus if a == 1 else 0.0))
            # Never cut through an empty slab: a cut must have content on both sides.
            score = np.where((last_occ >= 0) & (first_occ < L), score, np.inf)
            k = int(np.argmin(score))
            if best is None or score[k] < best[0]:
                best = (float(score[k]), a, int(cmin[a]) + k + 1)
        if best is None or not math.isfinite(best[0]):
            return None
        return best[1], best[2]

    # ---- merge pass

    def _merge(self, leaves: list[Leaf]) -> list[Leaf]:
        leaves = list(leaves)
        while True:
            faces: dict = {}
            for i, lf in enumerate(leaves):
                lo, hi = lf.box.lo, lf.box.hi
                for a in range(3):
                    o = tuple((lo[b], hi[b]) for b in range(3) if b != a)
                    faces.setdefault((a, hi[a], o), [None, None])[0] = i
                    faces.setdefault((a, lo[a], o), [None, None])[1] = i
            cands = []
            for (a, _, _), (i, j) in faces.items():
                if i is None or j is None:
                    continue
                hist = leaves[i].hist + leaves[j].hist
                slots = self.t.slots(hist)
                box = Box.union(leaves[i].box, leaves[j].box)
                content = _union_opt(leaves[i].content, leaves[j].content)
                if self._fits(slots, content.size if content else (0, 0, 0)):
                    cands.append((slots, i, j, box, hist, content))
            if not cands:
                return leaves
            cands.sort(key=lambda c: c[0])
            used: set[int] = set()
            merged = []
            for slots, i, j, box, hist, content in cands:
                if i in used or j in used:
                    continue
                used.update((i, j))
                merged.append(Leaf(box, np.concatenate([leaves[i].idx, leaves[j].idx]), hist, slots, content))
            leaves = [lf for k, lf in enumerate(leaves) if k not in used] + merged

    # ---- quality (lower is better), used to pick among multi-start results

    def _quality(self, leaves: list[Leaf]) -> float:
        if not leaves:
            return 0.0
        dims = np.array([lf.content.size if lf.content else (1, 1, 1) for lf in leaves], float)
        shape = self._shape(dims, np.ones(len(leaves))).sum()
        loads = np.array([lf.slots for lf in leaves], float) / self.p.capacity
        return float(shape + self.p.w_balance * loads.std() * len(leaves))


def _union_opt(a: Box | None, b: Box | None) -> Box | None:
    if a is None:
        return b
    if b is None:
        return a
    return Box.union(a, b)


# --------------------------------------------------------------------------- build order


def order_for_building(leaves: list[Leaf]) -> list[Leaf]:
    """Topological order on "A is below B with overlapping footprint", then
    nearest-next among the regions whose supports are already built."""
    n = len(leaves)
    if n <= 1:
        return list(leaves)
    lo = np.array([lf.box.lo for lf in leaves])
    hi = np.array([lf.box.hi for lf in leaves])
    # below[i, j]: i must be built before j
    fx = (lo[:, None, 0] < hi[None, :, 0]) & (lo[None, :, 0] < hi[:, None, 0])
    fz = (lo[:, None, 2] < hi[None, :, 2]) & (lo[None, :, 2] < hi[:, None, 2])
    below = fx & fz & (hi[:, None, 1] <= lo[None, :, 1])
    indeg = below.sum(0)
    center = (lo + hi) / 2.0
    done = np.zeros(n, bool)
    order = []
    cur = None
    for _ in range(n):
        ready = np.flatnonzero((indeg == 0) & ~done)
        if cur is None:
            k = ready[np.lexsort((center[ready, 2], center[ready, 0], lo[ready, 1]))[0]]
        else:
            d = center[ready] - center[cur]
            dist = np.hypot(d[:, 0], d[:, 2]) + 2.0 * np.abs(d[:, 1])
            k = ready[np.lexsort((center[ready, 2], center[ready, 0], lo[ready, 1], dist))[0]]
        order.append(k)
        done[k] = True
        indeg -= below[k]
        cur = k
    return [leaves[k] for k in order]
