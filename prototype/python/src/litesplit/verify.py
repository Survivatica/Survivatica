"""Exactness check: Union(Region_001..Region_N) == original schematic."""
from __future__ import annotations

from dataclasses import dataclass, field

import nbtlib
import numpy as np

from .structure import Structure, encode_positions, read_structure


@dataclass
class VerifyReport:
    ok: bool
    errors: list[str] = field(default_factory=list)
    stats: dict = field(default_factory=dict)


def _canonical(s: Structure) -> tuple[np.ndarray, np.ndarray]:
    """Sorted position keys and block-state identifiers of all non-air blocks."""
    keys = encode_positions(s.pos)
    idents = np.array([b.to_block_state_identifier() for b in s.palette], dtype=object)
    order = np.argsort(keys, kind="stable")
    return keys[order], idents[s.state[order]]


def _inter_volume(a, b) -> int:
    v = 1
    for l1, h1, l2, h2 in zip(a.lo, a.hi, b.lo, b.hi):
        v *= max(0, min(h1, h2) - max(l1, l2))
    return v


def _strip_pos(data, drop) -> str:
    return repr({k: v for k, v in data.items() if k not in drop})


def verify(original_path, split_path, capacity: int | None = None, resolver=None) -> VerifyReport:
    a = read_structure(original_path)
    b = read_structure(split_path)   # raises OverlapError if two regions disagree
    errors: list[str] = []

    # 1. regions are pairwise disjoint (no block can belong to two regions)
    boxes = b.source_boxes
    lo = np.array([bx.lo for bx in boxes]); hi = np.array([bx.hi for bx in boxes])
    inter = np.all((lo[:, None] < hi[None]) & (lo[None] < hi[:, None]), axis=2)
    np.fill_diagonal(inter, False)
    if inter.any():
        i, j = np.argwhere(inter)[0]
        errors.append(f"regions {i} and {j} overlap")

    # 2. exactly the same blocks, same positions, same block states
    ka, sa = _canonical(a)
    kb, sb = _canonical(b)
    if len(ka) != len(kb):
        errors.append(f"block count differs: original {len(ka)}, split {len(kb)}")
    elif not np.array_equal(ka, kb):
        errors.append("block positions differ")
    elif not np.array_equal(sa, sb):
        n = int((sa != sb).sum())
        errors.append(f"{n} block states differ")

    # 3. every original position (air included) is covered by a region. Output
    #    boxes are disjoint, so summing intersection volumes is exact.
    covered_volume = sum(bx.volume for bx in boxes)
    if not inter.any():
        for sbx in a.source_boxes:
            cov = sum(_inter_volume(sbx, bx) for bx in boxes)
            if cov != sbx.volume:
                errors.append(f"{sbx.volume - cov} original positions (air) not covered by any region")

    # 4. tile entities / entities / ticks preserved with their absolute positions
    for label, xa, xb, drop in (
        ("tile entities", a.tile_entities, b.tile_entities, {"x", "y", "z"}),
        ("block ticks", a.block_ticks, b.block_ticks, {"x", "y", "z"}),
        ("fluid ticks", a.fluid_ticks, b.fluid_ticks, {"x", "y", "z"}),
    ):
        ma = sorted((p, _strip_pos(d, drop)) for p, d in xa)
        mb = sorted((p, _strip_pos(d, drop)) for p, d in xb)
        if ma != mb:
            errors.append(f"{label} differ ({len(ma)} vs {len(mb)})")
    ea = sorted((tuple(round(c, 6) for c in p), _strip_pos(d, {"Pos"})) for p, d in a.entities)
    eb = sorted((tuple(round(c, 6) for c in p), _strip_pos(d, {"Pos"})) for p, d in b.entities)
    if ea != eb:
        errors.append(f"entities differ ({len(ea)} vs {len(eb)})")

    # 5. capacity
    if capacity is not None:
        from .materials import BlockItemResolver
        from .partition import MaterialTable
        t = MaterialTable.build(b, resolver or BlockItemResolver())
        for name, bx in zip(nbtlib.load(split_path)["Regions"].keys(), boxes):
            inside = np.all((b.pos >= bx.lo) & (b.pos < bx.hi), axis=1)
            sl = t.slots(t.histogram(b.state[inside]))
            if sl > capacity:
                errors.append(f"{name} needs {sl} slots > {capacity}")

    return VerifyReport(not errors, errors, {
        "blocks": int(len(ka)), "regions": len(boxes), "covered_volume": covered_volume,
        "tile_entities": len(b.tile_entities), "entities": len(b.entities)})
