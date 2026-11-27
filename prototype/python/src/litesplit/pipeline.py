"""High-level operations: split a schematic, report materials, verify."""
from __future__ import annotations

import json
import logging
from dataclasses import dataclass
from pathlib import Path

import numpy as np

from .materials import BlockItemResolver, MaterialLine, default_stack_sizes
from .partition import Leaf, MaterialTable, PartitionParams, PartitionResult, Partitioner
from .structure import Box, OutputRegion, Structure, encode_positions, read_structure, write_structure

log = logging.getLogger(__name__)


@dataclass
class RegionReport:
    name: str
    box: Box
    blocks: int
    slots: int
    capacity: int
    materials: list[MaterialLine]

    def to_dict(self) -> dict:
        return {
            "name": self.name,
            "min": list(self.box.lo), "max": [h - 1 for h in self.box.hi], "size": list(self.box.size),
            "blocks": self.blocks, "slots": self.slots, "capacity": self.capacity,
            "materials": [{"item": m.item_id, "quantity": m.quantity, "stack_size": m.stack_size,
                           "slots": m.slots} for m in self.materials],
        }

    def to_text(self) -> str:
        lines = [f"{self.name}  {self.box.size[0]}x{self.box.size[1]}x{self.box.size[2]} "
                 f"at {self.box.lo}",
                 f"  Blocks: {self.blocks:,}",
                 f"  Slots: {self.slots:,} / {self.capacity:,}"]
        for m in self.materials:
            lines.append(f"    {m.item_id:<40} qty {m.quantity:>9,}  stack {m.stack_size:>2}  slots {m.slots:>5,}")
        return "\n".join(lines)


def region_names(n: int) -> list[str]:
    width = max(3, len(str(n)))
    return [f"Region_{i + 1:0{width}d}" for i in range(n)]


def build_output_regions(structure: Structure, leaves: list[Leaf]) -> list[OutputRegion]:
    names = region_names(len(leaves))
    regions = [OutputRegion(nm, lf.box, np.sort(lf.idx)) for nm, lf in zip(names, leaves)]
    # block -> region lookup for tile entities / ticks (they sit on blocks)
    region_of = np.full(structure.block_count, -1, np.int64)
    for r, lf in enumerate(leaves):
        region_of[lf.idx] = r
    keys = encode_positions(structure.pos)
    order = np.argsort(keys)
    sorted_keys = keys[order]

    def locate_block(p) -> int:
        k = encode_positions(np.asarray([p], np.int64))[0]
        i = np.searchsorted(sorted_keys, k)
        if i < len(sorted_keys) and sorted_keys[i] == k:
            return int(region_of[order[i]])
        return locate_box(p)

    def locate_box(p) -> int:
        for r, lf in enumerate(leaves):
            if lf.box.contains(p):
                return r
        # outside every region (e.g. an entity hanging past the edge): nearest box
        d = [sum(max(l - c, 0, c - (h - 1)) ** 2 for c, l, h in zip(p, lf.box.lo, lf.box.hi)) for lf in leaves]
        return int(np.argmin(d))

    for p, data in structure.tile_entities:
        regions[locate_block(p)].tile_entities.append((p, data))
    for p, data in structure.block_ticks:
        regions[locate_block(p)].block_ticks.append((p, data))
    for p, data in structure.fluid_ticks:
        regions[locate_block(p)].fluid_ticks.append((p, data))
    for p, data in structure.entities:
        regions[locate_box(tuple(int(np.floor(c)) for c in p))].entities.append((p, data))
    return regions


def make_reports(structure: Structure, table: MaterialTable, leaves: list[Leaf],
                 names: list[str], capacity: int) -> list[RegionReport]:
    st = default_stack_sizes()
    return [RegionReport(nm, lf.box, lf.block_count, lf.slots, capacity, table.bill(lf.hist, st))
            for nm, lf in zip(names, leaves)]


@dataclass
class SplitOutcome:
    structure: Structure
    result: PartitionResult
    regions: list[OutputRegion]
    reports: list[RegionReport]
    total_slots_merged: int     # slots if everything were built at once
    lower_bound: int            # no partition can use fewer regions than this


def split_file(src, dst, params: PartitionParams | None = None, *, fluids: str = "ignore",
               split_files_dir=None, report_json=None) -> SplitOutcome:
    params = params or PartitionParams()
    structure = read_structure(src)
    table = MaterialTable.build(structure, BlockItemResolver(fluids=fluids))
    result = Partitioner(structure, table, params).run()
    regions = build_output_regions(structure, result.leaves)
    reports = make_reports(structure, table, result.leaves, [r.name for r in regions], params.capacity)
    desc = (structure.description + "\n" if structure.description else "") + \
        f"Split for survival: {len(regions)} regions of <= {params.capacity} slots (build in name order)."
    write_structure(dst, structure, regions, description=desc)
    if split_files_dir is not None:
        out = Path(split_files_dir)
        out.mkdir(parents=True, exist_ok=True)
        for r in regions:
            write_structure(out / f"{Path(dst).stem}_{r.name}.litematic", structure, [r],
                            name=f"{structure.name} - {r.name}", description=desc)
    if report_json is not None:
        Path(report_json).write_text(json.dumps({
            "source": str(src), "output": str(dst), "capacity": params.capacity,
            "regions": [r.to_dict() for r in reports]}, indent=2))
    whole = table.slots(table.histogram(structure.state))
    return SplitOutcome(structure, result, regions, reports, whole, max(1, -(-whole // params.capacity)))


def materials_of_file(path, fluids: str = "ignore", capacity: int = 1728) -> list[RegionReport]:
    """Material report for each region of an existing schematic."""
    import nbtlib
    from .structure import Box as _Box
    structure = read_structure(path)
    table = MaterialTable.build(structure, BlockItemResolver(fluids=fluids))
    names = [str(k) for k in nbtlib.load(path)["Regions"].keys()]
    reports = []
    for nm, box in zip(names, structure.source_boxes):
        inside = np.all((structure.pos >= box.lo) & (structure.pos < box.hi), axis=1)
        idx = np.flatnonzero(inside)
        hist = table.histogram(structure.state[idx])
        reports.append(RegionReport(nm, box, len(idx), table.slots(hist), capacity,
                                    table.bill(hist, default_stack_sizes())))
    return reports
