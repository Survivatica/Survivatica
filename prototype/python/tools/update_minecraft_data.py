"""Regenerate src/litesplit/data/minecraft_<version>.json from PrismarineJS/minecraft-data.

Usage:  python tools/update_minecraft_data.py 1.21.11

The generated file only keeps what litesplit needs:
  - items:  {item_name: max_stack_size}
  - blocks: [block_name, ...]   (used to check that every block maps to an item)
"""
import json
import sys
import urllib.request
from pathlib import Path

BASE = "https://raw.githubusercontent.com/PrismarineJS/minecraft-data/master/data/pc/{version}/{file}.json"


def fetch(version: str, file: str):
    with urllib.request.urlopen(BASE.format(version=version, file=file), timeout=30) as r:
        return json.load(r)


def main(version: str) -> None:
    items = fetch(version, "items")
    blocks = fetch(version, "blocks")
    meta = fetch(version, "version")
    out = {
        "minecraft_version": meta["minecraftVersion"],
        "source": "PrismarineJS/minecraft-data pc/" + version,
        "items": {i["name"]: int(i["stackSize"]) for i in sorted(items, key=lambda i: i["name"])},
        "blocks": sorted(b["name"] for b in blocks),
    }
    dest = Path(__file__).resolve().parents[1] / "src" / "litesplit" / "data" / f"minecraft_{version}.json"
    dest.write_text(json.dumps(out, separators=(",", ":"), sort_keys=False))
    print(f"wrote {dest} ({len(out['items'])} items, {len(out['blocks'])} blocks)")


if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else "1.21.11")
