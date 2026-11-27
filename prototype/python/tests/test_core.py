import numpy as np
import pytest
from litemapy import BlockState
from litemapy.storage import LitematicaBitArray

from conftest import SAMPLES, make_schematic
from litesplit import bitarray
from litesplit.litemapy_backend import read_blocks, region_boxes
from litesplit.materials import BlockItemResolver, default_stack_sizes, get_max_stack_size, slots_for
from litesplit.partition import MaterialTable, PartitionParams, Partitioner
from litesplit.pipeline import split_file
from litesplit.structure import OverlapError, read_structure
from litesplit.verify import verify


# --------------------------------------------------------------- bit array vs Litemapy


@pytest.mark.parametrize("nbits", [2, 3, 5, 7, 12, 13])
def test_bitarray_matches_litemapy(nbits):
    rnd = np.random.default_rng(nbits)
    size = 1000 + nbits
    vals = rnd.integers(0, 1 << nbits, size)
    ref = LitematicaBitArray(size, nbits)
    for i, v in enumerate(vals):
        ref[i] = int(v)
    packed = bitarray.pack(vals, nbits)
    assert [int(x) for x in packed] == ref._to_long_list()
    assert np.array_equal(bitarray.unpack(packed, size, nbits), vals)


# --------------------------------------------------------------- materials


def test_stack_sizes_from_data():
    assert get_max_stack_size("minecraft:stone") == 64
    assert get_max_stack_size("minecraft:oak_sign") == 16
    assert get_max_stack_size("minecraft:white_bed") == 1
    assert get_max_stack_size("minecraft:ender_pearl") == 16


def test_every_block_of_the_data_version_resolves_to_a_known_item():
    r = BlockItemResolver()
    st = default_stack_sizes()
    for b in st.blocks:
        for item, _ in r.items_for_state(BlockState("minecraft:" + b)):
            assert st.known_item(item), (b, item)


@pytest.mark.parametrize("state,expected", [
    (BlockState("minecraft:oak_slab", type="double"), [("minecraft:oak_slab", 2)]),
    (BlockState("minecraft:oak_door", half="upper"), []),
    (BlockState("minecraft:oak_door", half="lower"), [("minecraft:oak_door", 1)]),
    (BlockState("minecraft:red_bed", part="head"), []),
    (BlockState("minecraft:sea_pickle", pickles="4"), [("minecraft:sea_pickle", 4)]),
    (BlockState("minecraft:snow", layers="5"), [("minecraft:snow", 5)]),
    (BlockState("minecraft:oak_wall_sign"), [("minecraft:oak_sign", 1)]),
    (BlockState("minecraft:potted_poppy"), [("minecraft:flower_pot", 1), ("minecraft:poppy", 1)]),
    (BlockState("minecraft:grass"), [("minecraft:short_grass", 1)]),   # pre-1.20.3 id
    (BlockState("minecraft:water", level="0"), []),
])
def test_block_to_items(state, expected):
    assert BlockItemResolver().items_for_state(state) == expected


def test_fluids_as_buckets():
    r = BlockItemResolver(fluids="bucket")
    assert r.items_for_state(BlockState("minecraft:water", level="0")) == [("minecraft:water_bucket", 1)]
    assert r.items_for_state(BlockState("minecraft:water", level="3")) == []


def test_slots_are_not_additive():
    assert slots_for(32, 64) + slots_for(32, 64) == 2
    assert slots_for(64, 64) == 1
    assert slots_for(130, 64) == 3
    assert slots_for(17, 16) == 2


# --------------------------------------------------------------- reading


def test_fast_reader_matches_litemapy(synthetic):
    s = read_structure(synthetic)
    mine = {tuple(int(c) for c in p): s.palette[i].to_block_state_identifier() for p, i in zip(s.pos, s.state)}
    assert mine == read_blocks(synthetic)


@pytest.mark.parametrize("path", SAMPLES, ids=lambda p: p.stem)
def test_fast_reader_matches_litemapy_on_samples(path):
    s = read_structure(path)
    mine = {tuple(int(c) for c in p): s.palette[i].to_block_state_identifier() for p, i in zip(s.pos, s.state)}
    assert mine == read_blocks(path)


def test_conflicting_overlap_is_rejected(tmp_path):
    p = make_schematic(tmp_path / "o.litematic", regions=(((0, 0, 0), (4, 4, 4)), ((2, 2, 2), (4, 4, 4))),
                       density=1.0, seed=3)
    with pytest.raises(OverlapError):
        read_structure(p)


# --------------------------------------------------------------- splitting


def _check_split(src, dst, capacity, **kw):
    out = split_file(src, dst, PartitionParams(capacity=capacity), **kw)
    rep = verify(src, dst, capacity=capacity)
    assert rep.ok, rep.errors
    # Independent oracle: Litemapy reads the output and sees exactly the original blocks.
    assert read_blocks(dst) == read_blocks(src)
    boxes = region_boxes(dst)
    assert list(boxes) == [r.name for r in out.regions]
    assert all(r.slots <= capacity for r in out.reports)
    return out


@pytest.mark.parametrize("capacity", [1728, 60, 25, 8])
def test_split_synthetic_is_exact(synthetic, tmp_path, capacity):
    out = _check_split(synthetic, tmp_path / "out.litematic", capacity)
    total = sum(r.slots for r in out.reports)
    # cannot do better than the slot lower bound
    whole = read_structure(synthetic)
    t = MaterialTable.build(whole, BlockItemResolver())
    lb = -(-t.slots(t.histogram(whole.state)) // capacity)
    assert len(out.regions) >= lb
    assert total >= t.slots(t.histogram(whole.state))


@pytest.mark.parametrize("path", SAMPLES, ids=lambda p: p.stem)
@pytest.mark.parametrize("capacity", [1728, 100, 20])
def test_split_samples_is_exact(path, tmp_path, capacity):
    _check_split(path, tmp_path / "out.litematic", capacity, split_files_dir=tmp_path / "parts")
    assert len(list((tmp_path / "parts").glob("*.litematic"))) >= 1


def test_tile_entities_follow_their_block(synthetic, tmp_path):
    out = split_file(synthetic, tmp_path / "o.litematic", PartitionParams(capacity=10))
    for r in out.regions:
        for p, _ in r.tile_entities:
            assert r.box.contains(p)


def test_build_order_never_builds_above_before_below(synthetic, tmp_path):
    out = split_file(synthetic, tmp_path / "o.litematic", PartitionParams(capacity=15))
    boxes = [r.box for r in out.regions]
    for i, a in enumerate(boxes):
        for b in boxes[i + 1:]:
            overlap_xz = all(a.lo[k] < b.hi[k] and b.lo[k] < a.hi[k] for k in (0, 2))
            # b comes later, so it must not be entirely below a
            assert not (overlap_xz and b.hi[1] <= a.lo[1])


def test_regions_are_disjoint_boxes(synthetic, tmp_path):
    out = split_file(synthetic, tmp_path / "o.litematic", PartitionParams(capacity=12))
    boxes = [r.box for r in out.regions]
    for i, a in enumerate(boxes):
        for b in boxes[i + 1:]:
            assert not a.intersects(b)


def test_max_span(synthetic, tmp_path):
    out = split_file(synthetic, tmp_path / "o.litematic", PartitionParams(capacity=1728, max_span=8))
    for r in out.regions:
        idx = r.block_idx
        if len(idx):
            p = out.structure.pos[idx]
            ext = p.max(0) - p.min(0) + 1
            assert ext[0] <= 8 and ext[2] <= 8
    assert verify(synthetic, tmp_path / "o.litematic").ok


def test_capacity_too_small_is_rejected(synthetic):
    s = read_structure(synthetic)
    with pytest.raises(ValueError):
        Partitioner(s, MaterialTable.build(s, BlockItemResolver()), PartitionParams(capacity=1))
