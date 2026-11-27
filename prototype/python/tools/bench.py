"""Generate a large synthetic "city" schematic and time read / split / write / verify.

Usage: python tools/bench.py [size_xz] [height] [--litemapy]
"""
import resource
import sys
import time
from pathlib import Path

import numpy as np
from litemapy import BlockState

from litesplit.pipeline import split_file
from litesplit.structure import Box, OutputRegion, Structure, write_structure
from litesplit.verify import verify

PALETTE = ["air", "stone", "stone_bricks", "oak_planks", "spruce_planks", "glass", "white_concrete",
           "gray_concrete", "dirt", "grass_block", "cobblestone", "oak_log", "bricks", "sandstone",
           "smooth_stone", "deepslate_tiles", "polished_andesite", "oak_leaves", "lantern", "oak_stairs"]


def make_city(n: int, h: int, seed=1) -> Structure:
    rng = np.random.default_rng(seed)
    vol = np.zeros((n, h, n), np.int32)
    vol[:, 0, :] = 8   # dirt
    vol[:, 1, :] = 9   # grass
    step = 24
    for bx in range(0, n - step + 1, step):
        for bz in range(0, n - step + 1, step):
            w, d = rng.integers(10, step - 2, 2)
            top = int(rng.integers(10, h))
            mats = rng.choice(np.arange(1, len(PALETTE)), 4)
            x0, z0 = bx + 2, bz + 2
            b = vol[x0:x0 + w, 2:top, z0:z0 + d]
            b[...] = 0
            b[[0, -1], :, :] = mats[0]; b[:, :, [0, -1]] = mats[0]
            b[:, ::5, :] = mats[1]                 # floors every 5 layers
            win = rng.random(b.shape) < 0.15
            b[win & (b == mats[0])] = 5
            b[:, -1, :] = mats[2]
            b[rng.random(b.shape) < 0.01] = mats[3]
    nz = np.nonzero(vol)
    pos = np.stack(nz, 1).astype(np.int32)
    palette = [BlockState("minecraft:" + p) for p in PALETTE]
    return Structure(palette=palette, pos=pos, state=vol[nz].astype(np.int32),
                     source_boxes=[Box((0, 0, 0), (n, h, n))], name="bench city", data_version=4556,
                     version=7, sub_version=1)


def main():
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 400
    h = int(sys.argv[2]) if len(sys.argv) > 2 else 100
    out = Path("out"); out.mkdir(exist_ok=True)
    src, dst = out / f"bench_{n}x{h}.litematic", out / f"bench_{n}x{h}_survival.litematic"
    s = make_city(n, h)
    t = time.perf_counter()
    write_structure(src, s, [OutputRegion("city", Box((0, 0, 0), (n, h, n)), np.arange(s.block_count))])
    print(f"volume {n * h * n:,}  blocks {s.block_count:,}  write source {time.perf_counter() - t:.1f}s")
    t = time.perf_counter()
    res = split_file(src, dst)
    total = sum(r.slots for r in res.reports)
    print(f"split: {len(res.regions)} regions, {total:,} slots, {time.perf_counter() - t:.1f}s  "
          f"tried {res.result.tried}")
    t = time.perf_counter()
    rep = verify(src, dst, capacity=1728)
    print(f"verify: {rep.ok} {rep.errors} {time.perf_counter() - t:.1f}s")
    print(f"peak RSS {resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 1024:.0f} MB")
    if "--litemapy" in sys.argv:
        from litemapy import Schematic
        t = time.perf_counter()
        Schematic.load(str(src))
        print(f"litemapy Schematic.load: {time.perf_counter() - t:.1f}s")


if __name__ == "__main__":
    main()
