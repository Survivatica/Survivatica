"""Reference implementation using only Litemapy's public API.

Slow (one Python call per voxel) but independent from ``structure.py``'s NumPy
code, so tests use it as an oracle: what Litemapy reads from a file written by
litesplit must equal what litesplit wrote, and vice versa.
"""
from __future__ import annotations

from litemapy import Schematic


def read_blocks(path) -> dict[tuple[int, int, int], str]:
    """{schematic position: block state identifier} for every non-air block.

    When regions overlap, identical blocks are merged; conflicting ones raise.
    """
    schem = Schematic.load(str(path))
    blocks: dict[tuple[int, int, int], str] = {}
    for region in schem.regions.values():
        for x, y, z in region.block_positions():
            state = region[x, y, z]
            if state.id == "minecraft:air":
                continue
            p = (region.x + x, region.y + y, region.z + z)
            ident = state.to_block_state_identifier()
            if blocks.setdefault(p, ident) != ident:
                raise ValueError(f"conflicting overlap at {p}")
    return blocks


def region_boxes(path) -> dict[str, tuple[tuple[int, int, int], tuple[int, int, int]]]:
    """{region name: (min corner, max corner inclusive)} in schematic coordinates."""
    schem = Schematic.load(str(path))
    return {
        name: ((r.min_schem_x(), r.min_schem_y(), r.min_schem_z()),
               (r.max_schem_x(), r.max_schem_y(), r.max_schem_z()))
        for name, r in schem.regions.items()
    }
