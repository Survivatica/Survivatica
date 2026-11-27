import random
from pathlib import Path

import pytest
from litemapy import BlockState, Region, Schematic
from litemapy.minecraft import TileEntity
from nbtlib.tag import Compound, Int, String

ROOT = Path(__file__).resolve().parents[3]
SAMPLES = sorted((ROOT / "shématics").glob("*.litematic"))

MATERIALS = [
    BlockState("minecraft:stone"), BlockState("minecraft:oak_planks"),
    BlockState("minecraft:oak_slab", type="double"), BlockState("minecraft:oak_slab", type="bottom"),
    BlockState("minecraft:white_wool"), BlockState("minecraft:glass"),
    BlockState("minecraft:oak_sign", rotation="0", waterlogged="false"),    # stack 16
    BlockState("minecraft:white_bed", part="foot", facing="north", occupied="false"),  # stack 1
    BlockState("minecraft:white_bed", part="head", facing="north", occupied="false"),  # costs 0
    BlockState("minecraft:candle", candles="3", lit="false", waterlogged="false"),
    BlockState("minecraft:wall_torch", facing="north"),
    BlockState("minecraft:potted_poppy"),
    BlockState("minecraft:nether_portal", axis="x"),                        # costs nothing
]


def make_schematic(path, seed=0, regions=(((0, 0, 0), (20, 12, 16)), ((40, -3, 4), (-9, 7, -10))),
                   density=0.6, data_version=4189):
    """Random multi-material schematic built only with Litemapy's public API.

    The second region uses negative sizes on purpose.
    """
    rnd = random.Random(seed)
    regs = {}
    for n, ((x, y, z), (w, h, l)) in enumerate(regions):
        r = Region(x, y, z, w, h, l)
        for p in r.block_positions():
            # layered structure + noise so that geometry matters
            if rnd.random() < density:
                layer = (p[1] - r.min_y()) // 3
                r[p] = MATERIALS[(layer + rnd.randrange(3)) % len(MATERIALS)] if rnd.random() < 0.8 \
                    else rnd.choice(MATERIALS)
        # one chest with a tile entity
        cx, cy, cz = r.min_x(), r.min_y(), r.min_z()
        r[cx, cy, cz] = BlockState("minecraft:chest", facing="north", type="single", waterlogged="false")
        te = TileEntity(Compound({"id": String("minecraft:chest"), "x": Int(0), "y": Int(0), "z": Int(0)}))
        te.position = (cx - r.min_x(), cy - r.min_y(), cz - r.min_z())
        r.tile_entities.append(te)
        regs[f"R{n}"] = r
    s = Schematic(name="test", author="tests", regions=regs, mc_version=data_version)
    s.save(str(path))
    return path


@pytest.fixture
def synthetic(tmp_path):
    return make_schematic(tmp_path / "synthetic.litematic")
