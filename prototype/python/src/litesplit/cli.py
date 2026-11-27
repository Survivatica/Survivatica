"""Command line: litesplit split|materials|verify."""
from __future__ import annotations

import argparse
import logging
import sys
import time
from pathlib import Path

from .partition import PartitionParams


def _cmd_split(a) -> int:
    from .pipeline import split_file
    from .verify import verify
    dst = a.output or str(Path(a.input).with_name(Path(a.input).stem + "_survival.litematic"))
    params = PartitionParams(capacity=a.capacity, max_span=a.max_span)
    if a.fast:
        params.fill_targets = (0.95,)
    t0 = time.perf_counter()
    out = split_file(a.input, dst, params, fluids=a.fluids, split_files_dir=a.split_files,
                     report_json=a.report)
    dt = time.perf_counter() - t0
    s = out.structure
    total = sum(r.slots for r in out.reports)
    print(f"{a.input}: {s.block_count:,} blocks, bounding box {s.bounding_box().size}")
    print(f"-> {dst}: {len(out.regions)} regions, {total:,} slots in total "
          f"(fill {total / (len(out.regions) * a.capacity or 1):.0%}), {dt:.2f}s")
    print(f"   lower bound: {out.lower_bound} regions ({out.total_slots_merged:,} slots if built in one go)")
    print("   tried fill targets: " + ", ".join(f"{f:.2f}->{n}" for f, n, _ in out.result.tried))
    if not a.quiet:
        for r in out.reports:
            print()
            print(r.to_text() if a.details else
                  f"{r.name}  size {r.box.size}  at {r.box.lo}  blocks {r.blocks:,}  slots {r.slots:,}/{r.capacity:,}")
    if not a.no_verify:
        rep = verify(a.input, dst, capacity=a.capacity)
        print("\nverification:", "OK" if rep.ok else "FAILED", rep.stats)
        for e in rep.errors:
            print("  -", e)
        return 0 if rep.ok else 2
    return 0


def _cmd_materials(a) -> int:
    from .pipeline import materials_of_file
    for r in materials_of_file(a.input, fluids=a.fluids, capacity=a.capacity):
        print(r.to_text())
        print()
    return 0


def _cmd_verify(a) -> int:
    from .verify import verify
    rep = verify(a.original, a.split, capacity=a.capacity)
    print("OK" if rep.ok else "FAILED", rep.stats)
    for e in rep.errors:
        print("  -", e)
    return 0 if rep.ok else 2


def main(argv=None) -> int:
    p = argparse.ArgumentParser(prog="litesplit", description="Split .litematic files into survival-sized build regions.")
    sub = p.add_subparsers(dest="cmd", required=True)

    sp = sub.add_parser("split", help="split a schematic into regions that each fit in the shulker capacity")
    sp.add_argument("input")
    sp.add_argument("-o", "--output")
    sp.add_argument("--capacity", type=int, default=1728, help="slots per step (default 64 shulkers x 27 = 1728)")
    sp.add_argument("--max-span", type=int, default=None, help="optional max X/Z extent of a region")
    sp.add_argument("--fluids", choices=["ignore", "bucket"], default="ignore")
    sp.add_argument("--report", help="write a JSON material report here")
    sp.add_argument("--split-files", metavar="DIR", help="also write one .litematic per region (fallback)")
    sp.add_argument("--details", action="store_true", help="print the material list of every region")
    sp.add_argument("--quiet", action="store_true")
    sp.add_argument("--fast", action="store_true", help="single pass instead of multi-start")
    sp.add_argument("--no-verify", action="store_true")
    sp.set_defaults(func=_cmd_split)

    mp = sub.add_parser("materials", help="material list / slot count of each region of a schematic")
    mp.add_argument("input")
    mp.add_argument("--capacity", type=int, default=1728)
    mp.add_argument("--fluids", choices=["ignore", "bucket"], default="ignore")
    mp.set_defaults(func=_cmd_materials)

    vp = sub.add_parser("verify", help="check that a split schematic reproduces the original exactly")
    vp.add_argument("original")
    vp.add_argument("split")
    vp.add_argument("--capacity", type=int, default=None)
    vp.set_defaults(func=_cmd_verify)

    a = p.parse_args(argv)
    logging.basicConfig(level=logging.WARNING, format="%(levelname)s %(message)s")
    return a.func(a)


if __name__ == "__main__":
    sys.exit(main())
