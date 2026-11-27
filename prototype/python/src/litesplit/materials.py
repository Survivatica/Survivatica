"""Materials: which items a block state costs, and how many fit in one slot.

Two independent pieces, so the data source can change without touching the
partitioning algorithm:

* ``StackSizeProvider.get_max_stack_size(item_id) -> int``
* ``BlockItemResolver.items_for_state(state) -> [(item_id, count), ...]``

Stack sizes come from a JSON file generated from PrismarineJS/minecraft-data
(see ``tools/update_minecraft_data.py``), not from a hand-written list.
"""
from __future__ import annotations

import json
import logging
from dataclasses import dataclass, field
from functools import lru_cache
from importlib import resources
from typing import Iterable, Protocol

from litemapy import BlockState

log = logging.getLogger(__name__)

DEFAULT_DATA_VERSION = "1.21.11"
SHULKER_CAPACITY_SLOTS = 64 * 27  # 1728


def _strip_ns(item_id: str) -> str:
    return item_id.split(":", 1)[1] if ":" in item_id else item_id


def _ns(name: str) -> str:
    return name if ":" in name else "minecraft:" + name


# --------------------------------------------------------------------------- stack sizes


class StackSizeProvider(Protocol):
    def get_max_stack_size(self, item_id: str) -> int: ...


class MinecraftDataStackSizes:
    """Stack sizes read from a generated minecraft-data JSON file."""

    def __init__(self, version: str = DEFAULT_DATA_VERSION, default: int = 64) -> None:
        raw = resources.files("litesplit.data").joinpath(f"minecraft_{version}.json").read_text()
        data = json.loads(raw)
        self.minecraft_version: str = data["minecraft_version"]
        self.items: dict[str, int] = data["items"]
        self.blocks: set[str] = set(data["blocks"])
        self.default = default
        self._warned: set[str] = set()

    def known_item(self, item_id: str) -> bool:
        return _strip_ns(item_id) in self.items

    def get_max_stack_size(self, item_id: str) -> int:
        name = _strip_ns(item_id)
        size = self.items.get(name)
        if size is None:
            if item_id not in self._warned:
                log.warning("Unknown item %s: assuming stack size %d", item_id, self.default)
                self._warned.add(item_id)
            return self.default
        return size


@lru_cache(maxsize=None)
def default_stack_sizes() -> MinecraftDataStackSizes:
    return MinecraftDataStackSizes()


def get_max_stack_size(item_id: str) -> int:
    """Module-level convenience wrapper around the default provider."""
    return default_stack_sizes().get_max_stack_size(item_id)


def slots_for(quantity: int, stack_size: int) -> int:
    return -(-quantity // stack_size) if quantity > 0 else 0


# --------------------------------------------------------------------------- block -> items

# Blocks that never cost an item (technical blocks, or results of other blocks).
NO_ITEM = frozenset({
    "air", "cave_air", "void_air", "piston_head", "moving_piston", "fire", "soul_fire",
    "nether_portal", "end_portal", "end_gateway", "frosted_ice", "bubble_column",
})

# Blocks whose item has a different name. Pattern-based cases (wall signs, wall
# banners, potted plants, candle cakes...) are handled in code below.
RENAMED = {
    "tall_seagrass": "seagrass",
    "redstone_wire": "redstone",
    "tripwire": "string",
    "cocoa": "cocoa_beans",
    "wheat": "wheat_seeds",
    "carrots": "carrot",
    "potatoes": "potato",
    "beetroots": "beetroot_seeds",
    "torchflower_crop": "torchflower_seeds",
    "pitcher_crop": "pitcher_pod",
    "pumpkin_stem": "pumpkin_seeds",
    "attached_pumpkin_stem": "pumpkin_seeds",
    "melon_stem": "melon_seeds",
    "attached_melon_stem": "melon_seeds",
    "kelp_plant": "kelp",
    "bamboo_sapling": "bamboo",
    "sweet_berry_bush": "sweet_berries",
    "weeping_vines_plant": "weeping_vines",
    "twisting_vines_plant": "twisting_vines",
    "cave_vines": "glow_berries",
    "cave_vines_plant": "glow_berries",
    "big_dripleaf_stem": "big_dripleaf",
    "water_cauldron": "cauldron",
    "lava_cauldron": "cauldron",
    "powder_snow_cauldron": "cauldron",
    "wall_torch": "torch",
    "potted_bamboo": "bamboo",  # handled with flower pot below
}

# Block/item IDs renamed by Mojang. Old schematics (Litematica keeps the file's
# DataVersion and upgrades on load) still contain the old names.
LEGACY_RENAMES = {
    "grass": "short_grass",      # 1.20.3
    "grass_path": "dirt_path",   # 1.17
    "chain": "iron_chain",       # 1.21.9
}

FLUIDS = {"water": "water_bucket", "lava": "lava_bucket", "powder_snow": "powder_snow_bucket"}

# Properties that encode "several items in one block".
COUNT_PROPERTIES = ("candles", "pickles", "eggs", "layers", "flower_amount", "segment_amount")


@dataclass
class BlockItemResolver:
    """Maps a BlockState to the items a survival player needs to place it.

    Rules follow what Litematica's material list does for the common cases:
    double slabs cost 2, the upper half of doors / tall plants and the head of
    beds cost 0, candles / sea pickles / turtle eggs / snow layers / petals use
    their count property, wall variants map to their floor item, potted plants
    cost a flower pot plus the plant, etc.

    ``fluids``: "ignore" (default) means water/lava/powder snow cost nothing
    (renewable, usually placed from an infinite source); "bucket" means each
    *source* block costs one bucket (stack size 1, so 1 slot each).
    """

    stack_sizes: MinecraftDataStackSizes = field(default_factory=default_stack_sizes)
    fluids: str = "ignore"
    _unknown: set[str] = field(default_factory=set)

    def items_for_state(self, state: BlockState) -> list[tuple[str, int]]:
        name = _strip_ns(state.id)
        if not state.id.startswith("minecraft:"):
            # Modded block: best effort, same-named item.
            return [(state.id, 1)]
        props = dict(state.properties())
        if not self.stack_sizes.known_item(name) and name in LEGACY_RENAMES:
            name = LEGACY_RENAMES[name]

        if name in NO_ITEM:
            return []
        if name in FLUIDS:
            if self.fluids == "bucket" and props.get("level", "0") == "0":
                return [(_ns(FLUIDS[name]), 1)]
            return []

        # Parts of multi-block structures that are placed by another part.
        if props.get("half") == "upper":           # doors, tall flowers, tall grass, pitcher plant...
            return []
        if name.endswith("_bed") and props.get("part") == "head":
            return []

        count = 1
        if name.endswith("_slab") and props.get("type") == "double":
            count = 2
        for p in COUNT_PROPERTIES:
            if p in props and props[p].isdigit():
                count = int(props[p])
                break

        if name.startswith("potted_"):
            plant = RENAMED.get(name, name[len("potted_"):])
            plant = {"azalea_bush": "azalea", "flowering_azalea_bush": "flowering_azalea"}.get(plant, plant)
            return [(_ns("flower_pot"), 1), (_ns(plant), 1)]
        if name.endswith("candle_cake"):
            candle = name[: -len("_cake")]  # "candle" or "<color>_candle"
            return [(_ns("cake"), 1), (_ns(candle), 1)]

        return [(_ns(self.item_name_for_block(name)), count)]

    def item_name_for_block(self, name: str) -> str:
        if name in RENAMED:
            return RENAMED[name]
        if self.stack_sizes.known_item(name):
            return name
        for wall, floor in (("_wall_hanging_sign", "_hanging_sign"), ("_wall_sign", "_sign"),
                            ("_wall_banner", "_banner"), ("_wall_torch", "_torch"),
                            ("_wall_skull", "_skull"), ("_wall_head", "_head"),
                            ("_wall_fan", "_fan")):
            if name.endswith(wall):
                return name[: -len(wall)] + floor
        if name not in self._unknown:
            log.warning("No item known for block minecraft:%s, assuming same-named item", name)
            self._unknown.add(name)
        return name


# --------------------------------------------------------------------------- material bills


@dataclass(frozen=True)
class MaterialLine:
    item_id: str
    quantity: int
    stack_size: int

    @property
    def slots(self) -> int:
        return slots_for(self.quantity, self.stack_size)


def bill_of_materials(counts: dict[str, int], stack_sizes: StackSizeProvider) -> list[MaterialLine]:
    lines = [MaterialLine(i, q, stack_sizes.get_max_stack_size(i)) for i, q in counts.items() if q > 0]
    lines.sort(key=lambda m: (-m.slots, -m.quantity, m.item_id))
    return lines


def total_slots(lines: Iterable[MaterialLine]) -> int:
    return sum(m.slots for m in lines)
