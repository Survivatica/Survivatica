use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use glam::IVec3;
use litestudio_nbt::{Compound, Compression, List, Tag, to_bytes};
use litestudio_schematic::{BlockBox, BlockState};

use crate::chunk::pack_spanning;
use crate::testutil::pack;
use crate::*;

fn temp_dir() -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "litestudio-world-test-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn state_nbt(id: &str, props: &[(&str, &str)], modern: bool) -> Tag {
    let (name_key, props_key) = if modern { ("id", "properties") } else { ("Name", "Properties") };
    let mut c = Compound::new();
    c.insert(name_key.into(), Tag::String(id.into()));
    if !props.is_empty() {
        let p: Compound = props.iter().map(|(k, v)| ((*k).to_owned(), Tag::String((*v).to_owned()))).collect();
        c.insert(props_key.into(), Tag::Compound(p));
    }
    Tag::Compound(c)
}

/// A 1.18+ chunk: `blocks` are (local x, y, local z, state index into
/// `palette`); everything else is the first palette entry (air).
fn chunk_nbt(cx: i32, cz: i32, palette: &[Tag], blocks: &[(i32, i32, i32, u16)]) -> Compound {
    let mut sections: std::collections::BTreeMap<i32, Vec<u16>> = Default::default();
    for &(x, y, z, s) in blocks {
        let sec = sections.entry(y.div_euclid(16)).or_insert_with(|| vec![0; 4096]);
        sec[(y.rem_euclid(16) * 256 + z * 16 + x) as usize] = s;
    }
    let bits = (usize::BITS - (palette.len() - 1).leading_zeros()).max(4);
    let list: Vec<Compound> = sections
        .into_iter()
        .map(|(y, ix)| {
            let mut bs = Compound::new();
            bs.insert("palette".into(), Tag::List(List { element_type: palette[0].id(), items: palette.to_vec() }));
            bs.insert("data".into(), Tag::LongArray(pack(&ix, bits)));
            let mut s = Compound::new();
            s.insert("Y".into(), Tag::Byte(y as i8));
            s.insert("block_states".into(), Tag::Compound(bs));
            s
        })
        .collect();
    let mut root = Compound::new();
    root.insert("DataVersion".into(), Tag::Int(4671));
    root.insert("xPos".into(), Tag::Int(cx));
    root.insert("zPos".into(), Tag::Int(cz));
    root.insert("yPos".into(), Tag::Int(-4));
    root.insert("sections".into(), Tag::List(List::of_compounds(list)));
    root
}

/// Write a region file holding `chunks` (compression scheme per chunk).
fn write_region(dir: &Path, rx: i32, rz: i32, chunks: &[(i32, i32, &Compound, u8, u32)]) {
    let encoded: Vec<_> = chunks
        .iter()
        .map(|&(cx, cz, nbt, scheme, t)| {
            let payload = match scheme {
                4 => crate::lz4block::encode(&to_bytes("", nbt, Compression::None).unwrap()),
                s => crate::testutil::encode(nbt, s),
            };
            (cx, cz, payload, scheme, t)
        })
        .collect();
    crate::testutil::write_region(dir, rx, rz, &encoded);
}

fn palette() -> Vec<Tag> {
    vec![
        state_nbt("minecraft:air", &[], false),
        state_nbt("minecraft:stone", &[], false),
        state_nbt("minecraft:oak_stairs", &[("facing", "north"), ("half", "bottom")], false),
    ]
}

#[test]
fn unpacks_both_layouts() {
    let ix: Vec<u16> = (0..4096).map(|i| (i * 7 % 37) as u16).collect();
    for spanning in [true, false] {
        let mut s = Compound::new();
        s.insert("Y".into(), Tag::Byte(0));
        let pal: Vec<Tag> = (0..37).map(|i| Tag::String(format!("minecraft:b{i}"))).collect();
        s.insert("Palette".into(), Tag::List(List { element_type: 8, items: pal }));
        // Before 1.16 indices span longs; after, they don't.
        let (dv, data) = if spanning { (2500, pack_spanning(&ix, 6)) } else { (2600, pack(&ix, 6)) };
        s.insert("BlockStates".into(), Tag::LongArray(data));
        let mut level = Compound::new();
        level.insert("xPos".into(), Tag::Int(0));
        level.insert("zPos".into(), Tag::Int(0));
        level.insert("Sections".into(), Tag::List(List::of_compounds([s])));
        let mut root = Compound::new();
        root.insert("DataVersion".into(), Tag::Int(dv));
        root.insert("Level".into(), Tag::Compound(level));
        let c = parse_chunk(&root).unwrap();
        let got: Vec<u16> = c.sections[0].indices.clone().unwrap();
        assert_eq!(got, ix, "data version {dv}");
    }
}

#[test]
fn modern_palette_entries() {
    // 26.3: `id`/`properties`, or a bare string.
    let pal = vec![
        Tag::String("minecraft:air".into()),
        state_nbt("minecraft:oak_log", &[("axis", "y")], true),
        Tag::String("minecraft:dirt".into()),
    ];
    let root = chunk_nbt(0, 0, &pal, &[(1, 2, 3, 1), (0, 0, 0, 2)]);
    let c = parse_chunk(&root).unwrap();
    let s = &c.sections[0];
    assert_eq!(s.state_at(2 * 256 + 3 * 16 + 1), &BlockState::new("minecraft:oak_log", [("axis", "y")]));
    assert_eq!(s.state_at(0).id(), "minecraft:dirt");
}

#[test]
fn reads_an_area_with_every_compression() {
    let dir = temp_dir();
    let pal = palette();
    // Chunks (0,0) zlib, (1,0) gzip, (0,1) LZ4, (1,1) none; plus region -1 (chunk -1,0).
    let c00 = chunk_nbt(0, 0, &pal, &[(5, 64, 5, 1), (6, 64, 5, 2)]);
    let c10 = chunk_nbt(1, 0, &pal, &[(0, 65, 0, 1)]);
    let c01 = chunk_nbt(0, 1, &pal, &[(15, -10, 15, 1)]);
    let c11 = chunk_nbt(1, 1, &pal, &[(3, 70, 3, 2)]);
    let cm = chunk_nbt(-1, 0, &pal, &[(15, 64, 0, 1)]);
    write_region(&dir, 0, 0, &[(0, 0, &c00, 2, 100), (1, 0, &c10, 1, 100), (0, 1, &c01, 4, 100), (1, 1, &c11, 3, 100)]);
    write_region(&dir, -1, 0, &[(-1, 0, &cm, 2, 100)]);

    let bounds = BlockBox::new(IVec3::new(-1, -20, 0), IVec3::new(32, 100, 32));
    let mut area = AreaReader::new(&dir, bounds);
    let cancel = AtomicBool::new(false);
    let r = area.refresh(&cancel).unwrap();
    assert_eq!((r.chunks, r.reread, r.failed), (6, 5, 0));
    assert_eq!(r.missing, 1); // chunk (-1, 1)
    let s = area.structure("test");
    let mut got: Vec<(IVec3, String)> = s
        .positions
        .iter()
        .zip(&s.states)
        .map(|(&p, &i)| (p + bounds.min, s.palette[i as usize].id().to_owned()))
        .collect();
    got.sort_by_key(|(p, _)| (p.x, p.y, p.z));
    let expect = [
        (IVec3::new(-1, 64, 0), "minecraft:stone"),
        (IVec3::new(5, 64, 5), "minecraft:stone"),
        (IVec3::new(6, 64, 5), "minecraft:oak_stairs"),
        (IVec3::new(15, -10, 31), "minecraft:stone"),
        (IVec3::new(16, 65, 0), "minecraft:stone"),
        (IVec3::new(19, 70, 19), "minecraft:oak_stairs"),
    ];
    let expect: Vec<(IVec3, String)> = expect.iter().map(|(p, s)| (*p, (*s).to_owned())).collect();
    assert_eq!(got, expect);
    assert_eq!(s.source_boxes, vec![BlockBox::new(IVec3::ZERO, bounds.size())]);

    // Nothing saved since: nothing read again.
    let r = area.refresh(&cancel).unwrap();
    assert_eq!((r.reread, r.changed), (0, false));

    // One chunk saved again with a new block: only it is read.
    let c00b = chunk_nbt(0, 0, &pal, &[(5, 64, 5, 1), (6, 64, 5, 2), (7, 64, 5, 1)]);
    write_region(
        &dir,
        0,
        0,
        &[(0, 0, &c00b, 2, 200), (1, 0, &c10, 1, 100), (0, 1, &c01, 4, 100), (1, 1, &c11, 3, 100)],
    );
    let r = area.refresh(&cancel).unwrap();
    assert_eq!((r.reread, r.changed, r.newest_save), (1, true, 200));
    assert_eq!(area.structure("test").block_count(), 7);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn torn_chunk_is_reported_not_fatal() {
    let dir = temp_dir();
    let pal = palette();
    let c00 = chunk_nbt(0, 0, &pal, &[(1, 1, 1, 1)]);
    // Header says chunk (1,0) is there, but its sector holds chunk (0,0).
    let c10 = chunk_nbt(0, 0, &pal, &[(1, 1, 1, 1)]);
    write_region(&dir, 0, 0, &[(0, 0, &c00, 2, 1), (1, 0, &c10, 2, 1)]);
    let mut area = AreaReader::new(&dir, BlockBox::new(IVec3::ZERO, IVec3::new(32, 16, 16)));
    let r = area.refresh(&AtomicBool::new(false)).unwrap();
    assert_eq!((r.reread, r.failed), (1, 1));
    assert!(area.last_error.as_deref().unwrap().contains("instead"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn external_chunk_file() {
    let dir = temp_dir();
    let pal = palette();
    let c = chunk_nbt(2, 3, &pal, &[(0, 0, 0, 1)]);
    // Stub in the region file (compression byte | 0x80), data in c.2.3.mcc.
    let mut header = vec![0u8; 8192 + 4096];
    let i = (2 + 3 * 32) * 4;
    header[i..i + 3].copy_from_slice(&[0, 0, 2]);
    header[i + 3] = 1;
    header[8192..8197].copy_from_slice(&[0, 0, 0, 1, 0x82]);
    std::fs::write(dir.join("r.0.0.mca"), header).unwrap();
    std::fs::write(dir.join("c.2.3.mcc"), to_bytes("", &c, Compression::Zlib).unwrap()).unwrap();
    let slot = read_header(&dir.join("r.0.0.mca")).unwrap().unwrap().slot(2, 3);
    let root = read_chunk_nbt(&dir, 2, 3, slot).unwrap();
    assert_eq!(parse_chunk(&root).unwrap().x, 2);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn world_layouts_and_player() {
    let dir = temp_dir();
    let mut player = Compound::new();
    player.insert(
        "Pos".into(),
        Tag::List(List { element_type: 6, items: vec![Tag::Double(10.5), Tag::Double(64.0), Tag::Double(-3.2)] }),
    );
    player.insert("Dimension".into(), Tag::String("minecraft:the_nether".into()));
    let mut data = Compound::new();
    data.insert("LevelName".into(), Tag::String("My world".into()));
    data.insert("Player".into(), Tag::Compound(player));
    let mut root = Compound::new();
    root.insert("Data".into(), Tag::Compound(data));
    litestudio_nbt::write_file(dir.join("level.dat"), &root, Compression::Gzip).unwrap();
    std::fs::create_dir_all(dir.join("region")).unwrap();
    std::fs::create_dir_all(dir.join("dimensions/minecraft/the_nether/region")).unwrap();

    let w = World::open(&dir).unwrap();
    assert_eq!(w.name, "My world");
    let p = w.player.unwrap();
    assert_eq!((p.pos.x, p.dimension), (10.5, Dimension::Nether));
    assert_eq!(w.region_dir(Dimension::Overworld).unwrap(), dir.join("region"));
    assert_eq!(w.region_dir(Dimension::Nether).unwrap(), dir.join("dimensions/minecraft/the_nether/region"));
    assert_eq!(w.dimensions(), vec![Dimension::Overworld, Dimension::Nether]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn litematica_placements() {
    let json = r#"{"placements": {"placements": [
        {"schematic": "/s/house.litematic", "name": "house", "origin": [100, 64, -20],
         "rotation": "CLOCKWISE_90", "mirror": "NONE", "enabled": true},
        {"name": "broken"}
    ], "selected": 0}}"#;
    let p = litematica::parse_file(json, Path::new("litematica_x.json"));
    assert_eq!(p.len(), 1);
    assert_eq!((p[0].origin, p[0].quarter_turns()), (IVec3::new(100, 64, -20), 1));
}
