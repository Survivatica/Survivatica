"""Regenerate crates/materials/data/minecraft_<version>.json from PrismarineJS/minecraft-data.

    python3 tools/update_minecraft_data.py 1.21.11

Keeps only what Litestudio needs:
  items:        {item: max stack size}
  blocks:       [block, ...]
  block_states: {block: [[property, [values...], default], ...]}   (vanilla property order)
"""
import json
import sys
import urllib.request
from pathlib import Path

BASE = "https://raw.githubusercontent.com/PrismarineJS/minecraft-data/master/data/pc/{version}/{file}.json"


def fetch(version, name):
    with urllib.request.urlopen(BASE.format(version=version, file=name), timeout=30) as r:
        return json.load(r)


def property_values(state):
    if state["type"] == "bool":
        return ["true", "false"]  # vanilla BooleanProperty order
    return [str(v) for v in state["values"]]


def block_states(block):
    """Properties with their values and default, decoded from the default state id."""
    props = [(s["name"], property_values(s)) for s in block.get("states", [])]
    index = block["defaultState"] - block["minStateId"]
    defaults = []
    # The last property varies fastest in state ids.
    for name, values in reversed(props):
        defaults.append(values[index % len(values)])
        index //= len(values)
    defaults.reverse()
    return [[name, values, default] for (name, values), default in zip(props, defaults)]


def main(version):
    items = fetch(version, "items")
    blocks = fetch(version, "blocks")
    meta = fetch(version, "version")
    out = {
        "minecraft_version": meta["minecraftVersion"],
        "source": "PrismarineJS/minecraft-data pc/" + version,
        "items": {i["name"]: int(i["stackSize"]) for i in sorted(items, key=lambda i: i["name"])},
        "blocks": sorted(b["name"] for b in blocks),
        "block_states": {b["name"]: block_states(b) for b in sorted(blocks, key=lambda b: b["name"])},
    }
    dest = Path(__file__).resolve().parents[1] / "crates" / "materials" / "data" / f"minecraft_{version}.json"
    dest.write_text(json.dumps(out, separators=(",", ":")))
    print(f"wrote {dest}: {len(out['items'])} items, {len(out['blocks'])} blocks")


if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else "1.21.11")
