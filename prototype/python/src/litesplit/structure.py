"""In-memory model of a schematic and fast .litematic read/write.

Why not only Litemapy's ``Schematic.load`` / ``Schematic.save``?
Litemapy 0.11 decodes and encodes block arrays with a pure-Python triple loop
(one ``LitematicaBitArray`` access per voxel), and exposes no public bulk
accessor for a region's index array. That is fine for small builds but takes
minutes for multi-million-voxel schematics. So the *block array* is
(de)serialised here with NumPy (``bitarray.py``), while everything else reuses
Litemapy's public classes: ``BlockState.from_nbt/to_nbt``,
``TileEntity.from_nbt`` + ``.position``, ``Entity.from_nbt`` + ``.position``.
``litemapy_backend.py`` provides a pure-Litemapy reader/writer, and the tests
check both paths produce identical results.

Coordinate conventions (Litematica format, verified against Litemapy):
  * a region has ``Position`` p and signed ``Size`` s; its blocks span
    ``min(p, p+s+1) .. max(p, p+s-1)`` in schematic coordinates;
  * block array index = y*|sx*sz| + z*|sx| + x, with x,y,z relative to the
    region's MIN corner;
  * TileEntities and Pending*Ticks store x/y/z relative to the MIN corner;
  * Entities store ``Pos`` relative to the region's ``Position`` corner.
"""
from __future__ import annotations

import copy
from dataclasses import dataclass, field

import nbtlib
import numpy as np
from litemapy import BlockState
from litemapy.minecraft import Entity, TileEntity
from nbtlib.tag import Compound, Int, IntArray, List, Long, LongArray, String

from . import bitarray

AIR = BlockState("minecraft:air")


@dataclass(frozen=True)
class Box:
    """Axis-aligned box, ``lo`` inclusive, ``hi`` exclusive (schematic coords)."""
    lo: tuple[int, int, int]
    hi: tuple[int, int, int]

    @property
    def size(self) -> tuple[int, int, int]:
        return tuple(h - l for l, h in zip(self.lo, self.hi))  # type: ignore[return-value]

    @property
    def volume(self) -> int:
        sx, sy, sz = self.size
        return sx * sy * sz

    def contains(self, p) -> bool:
        return all(l <= c < h for c, l, h in zip(p, self.lo, self.hi))

    def intersects(self, o: "Box") -> bool:
        return all(a < d and c < b for a, b, c, d in zip(self.lo, self.hi, o.lo, o.hi))

    def split(self, axis: int, at: int) -> tuple["Box", "Box"]:
        hi1 = list(self.hi); hi1[axis] = at
        lo2 = list(self.lo); lo2[axis] = at
        return Box(self.lo, tuple(hi1)), Box(tuple(lo2), self.hi)

    @staticmethod
    def union(a: "Box", b: "Box") -> "Box":
        return Box(tuple(map(min, a.lo, b.lo)), tuple(map(max, a.hi, b.hi)))


@dataclass
class Structure:
    """Every non-air block of a schematic in schematic coordinates.

    ``pos[i]`` / ``state[i]`` describe block i; ``palette[state[i]]`` is its
    BlockState. ``palette[0]`` is always air and never appears in ``state``.
    """
    palette: list[BlockState]
    pos: np.ndarray            # (N, 3) int32
    state: np.ndarray          # (N,) int32
    source_boxes: list[Box]
    tile_entities: list[tuple[tuple[int, int, int], Compound]] = field(default_factory=list)
    entities: list[tuple[tuple[float, float, float], Compound]] = field(default_factory=list)
    block_ticks: list[tuple[tuple[int, int, int], Compound]] = field(default_factory=list)
    fluid_ticks: list[tuple[tuple[int, int, int], Compound]] = field(default_factory=list)
    # metadata
    name: str = "Unnamed"
    author: str = ""
    description: str = ""
    version: int = 6
    sub_version: int = 1
    data_version: int = 0
    created: int = 0
    preview: IntArray | None = None

    @property
    def block_count(self) -> int:
        return len(self.state)

    def bounding_box(self) -> Box:
        b = self.source_boxes[0]
        for o in self.source_boxes[1:]:
            b = Box.union(b, o)
        return b


# --------------------------------------------------------------------------- reading


def _region_min_corner(pos: Compound, size: Compound) -> tuple[tuple[int, int, int], tuple[int, int, int]]:
    p = (int(pos["x"]), int(pos["y"]), int(pos["z"]))
    s = (int(size["x"]), int(size["y"]), int(size["z"]))
    if 0 in s:
        raise ValueError("region with a zero dimension")
    lo = tuple(pc if sc > 0 else pc + sc + 1 for pc, sc in zip(p, s))
    return lo, tuple(abs(v) for v in s)  # type: ignore[return-value]


def decode_region_indices(region_nbt: Compound, palette_len: int) -> np.ndarray:
    """Region palette indices as an (sx, sy, sz) uint32 array (x, y, z order)."""
    _, (sx, sy, sz) = _region_min_corner(region_nbt["Position"], region_nbt["Size"])
    nbits = bitarray.bits_for_palette(palette_len)
    flat = bitarray.unpack(region_nbt["BlockStates"], sx * sy * sz, nbits)
    return flat.reshape(sy, sz, sx).transpose(2, 0, 1)


def read_structure(path) -> Structure:
    root = nbtlib.load(path)
    meta = root["Metadata"]
    palette: list[BlockState] = [AIR]
    index_of: dict[str, int] = {AIR.to_block_state_identifier(): 0}
    pos_parts, state_parts, boxes = [], [], []
    tes, ents, bticks, fticks = [], [], [], []
    for _, reg in root["Regions"].items():
        lo, size = _region_min_corner(reg["Position"], reg["Size"])
        boxes.append(Box(lo, tuple(l + s for l, s in zip(lo, size))))
        local = [BlockState.from_nbt(b) for b in reg["BlockStatePalette"]]
        lut = np.empty(len(local), dtype=np.int32)
        for i, bs in enumerate(local):
            key = bs.to_block_state_identifier()
            if key not in index_of:
                index_of[key] = len(palette)
                palette.append(bs)
            lut[i] = index_of[key]
        idx = decode_region_indices(reg, len(local))
        if idx.size and int(idx.max()) >= len(local):
            raise ValueError("block index out of palette range")
        g = lut[idx]
        nz = np.nonzero(g)
        pos_parts.append(np.stack(nz, axis=1).astype(np.int32) + np.asarray(lo, np.int32))
        state_parts.append(g[nz])
        origin = (int(reg["Position"]["x"]), int(reg["Position"]["y"]), int(reg["Position"]["z"]))
        for te_nbt in reg.get("TileEntities", []):
            te = TileEntity.from_nbt(te_nbt)
            tes.append((tuple(a + b for a, b in zip(te.position, lo)), te.data))
        for e_nbt in reg.get("Entities", []):
            e = Entity.from_nbt(e_nbt)
            ents.append((tuple(a + b for a, b in zip(e.position, origin)), e.data))
        for key, dest in (("PendingBlockTicks", bticks), ("PendingFluidTicks", fticks)):
            for t in reg.get(key, []):
                dest.append(((int(t["x"]) + lo[0], int(t["y"]) + lo[1], int(t["z"]) + lo[2]), t))

    pos = np.concatenate(pos_parts) if pos_parts else np.zeros((0, 3), np.int32)
    state = np.concatenate(state_parts) if state_parts else np.zeros(0, np.int32)
    pos, state = _resolve_overlaps(pos, state)
    return Structure(
        palette=palette, pos=pos, state=state.astype(np.int32), source_boxes=boxes,
        tile_entities=tes, entities=ents, block_ticks=bticks, fluid_ticks=fticks,
        name=str(meta.get("Name", "Unnamed")), author=str(meta.get("Author", "")),
        description=str(meta.get("Description", "")), version=int(root["Version"]),
        sub_version=int(root.get("SubVersion", 0)), data_version=int(root["MinecraftDataVersion"]),
        created=int(meta.get("TimeCreated", 0)), preview=meta.get("PreviewImageData"),
    )


class OverlapError(ValueError):
    pass


def _resolve_overlaps(pos: np.ndarray, state: np.ndarray):
    """Litematica allows overlapping regions. Identical duplicates are merged;
    two different non-air blocks at the same position are ambiguous -> error."""
    if len(pos) == 0:
        return pos, state
    keys = encode_positions(pos)
    order = np.argsort(keys, kind="stable")
    k = keys[order]
    dup = np.flatnonzero(k[1:] == k[:-1])
    if len(dup) == 0:
        return pos, state
    s = state[order]
    conflict = dup[s[dup] != s[dup + 1]]
    if len(conflict):
        p = pos[order[conflict[0]]]
        raise OverlapError(f"overlapping regions disagree at {tuple(int(c) for c in p)}")
    keep = np.ones(len(k), bool)
    keep[dup + 1] = False
    sel = np.sort(order[keep])
    return pos[sel], state[sel]


def encode_positions(pos: np.ndarray) -> np.ndarray:
    p = pos.astype(np.int64) + (1 << 20)
    return (p[:, 0] << 42) | (p[:, 1] << 21) | p[:, 2]


# --------------------------------------------------------------------------- writing


@dataclass
class OutputRegion:
    name: str
    box: Box
    block_idx: np.ndarray                      # indices into Structure.pos/state
    tile_entities: list = field(default_factory=list)   # (abs pos, Compound)
    entities: list = field(default_factory=list)
    block_ticks: list = field(default_factory=list)
    fluid_ticks: list = field(default_factory=list)


def encode_region(structure: Structure, out: OutputRegion) -> Compound:
    box = out.box
    lo = np.asarray(box.lo, np.int32)
    sx, sy, sz = box.size
    states = structure.state[out.block_idx]
    present = np.unique(states)
    present = present[present != 0]
    local_palette = [AIR] + [structure.palette[i] for i in present]
    lut = np.zeros(len(structure.palette), dtype=np.uint32)
    lut[present] = np.arange(1, len(present) + 1, dtype=np.uint32)
    dense = np.zeros((sx, sy, sz), dtype=np.uint32)
    rel = structure.pos[out.block_idx] - lo
    if len(rel) and ((rel < 0).any() or (rel >= np.asarray(box.size)).any()):
        raise ValueError(f"block outside of region {out.name}")
    dense[rel[:, 0], rel[:, 1], rel[:, 2]] = lut[states]
    nbits = bitarray.bits_for_palette(len(local_palette))
    packed = bitarray.pack(dense.transpose(1, 2, 0).ravel(), nbits)

    def rel_te(items, cls):
        res = []
        for p, data in items:
            obj = cls.from_nbt(copy.deepcopy(data))
            obj.position = tuple(int(a - b) for a, b in zip(p, box.lo))
            res.append(obj.to_nbt())
        return res

    def rel_tick(items):
        res = []
        for p, data in items:
            t = copy.deepcopy(data)
            for k, a, b in zip("xyz", p, box.lo):
                t[k] = Int(a - b)
            res.append(t)
        return res

    ents = []
    for p, data in out.entities:
        e = Entity.from_nbt(copy.deepcopy(data))
        e.position = tuple(float(a - b) for a, b in zip(p, box.lo))  # Position corner == min corner here
        ents.append(e.to_nbt())

    reg = Compound()
    reg["Position"] = Compound({"x": Int(box.lo[0]), "y": Int(box.lo[1]), "z": Int(box.lo[2])})
    reg["Size"] = Compound({"x": Int(sx), "y": Int(sy), "z": Int(sz)})
    reg["BlockStatePalette"] = List[Compound]([b.to_nbt() for b in local_palette])
    reg["Entities"] = List[Compound](ents)
    reg["TileEntities"] = List[Compound](rel_te(out.tile_entities, TileEntity))
    reg["PendingBlockTicks"] = List[Compound](rel_tick(out.block_ticks))
    reg["PendingFluidTicks"] = List[Compound](rel_tick(out.fluid_ticks))
    reg["BlockStates"] = LongArray(packed)
    return reg


def write_structure(path, structure: Structure, regions: list[OutputRegion], *,
                    name: str | None = None, description: str | None = None,
                    software: str = "litesplit") -> None:
    if not regions:
        raise ValueError("nothing to write")
    import time
    enc = Box(regions[0].box.lo, regions[0].box.hi)
    for r in regions[1:]:
        enc = Box.union(enc, r.box)
    root = Compound()
    root["MinecraftDataVersion"] = Int(structure.data_version)
    root["Version"] = Int(structure.version)
    root["SubVersion"] = Int(structure.sub_version)
    meta = Compound()
    meta["Name"] = String(name if name is not None else structure.name)
    meta["Author"] = String(structure.author)
    meta["Description"] = String(description if description is not None else structure.description)
    meta["RegionCount"] = Int(len(regions))
    meta["TimeCreated"] = Long(structure.created or int(time.time() * 1000))
    meta["TimeModified"] = Long(int(time.time() * 1000))
    meta["TotalBlocks"] = Int(sum(len(r.block_idx) for r in regions))
    meta["TotalVolume"] = Int(sum(r.box.volume for r in regions))
    meta["EnclosingSize"] = Compound({"x": Int(enc.size[0]), "y": Int(enc.size[1]), "z": Int(enc.size[2])})
    meta["Software"] = String(software)
    if structure.preview is not None:
        meta["PreviewImageData"] = structure.preview
    root["Metadata"] = meta
    regs = Compound()
    for r in regions:
        regs[r.name] = encode_region(structure, r)
    root["Regions"] = regs
    nbtlib.File(root, gzipped=True).save(path)
