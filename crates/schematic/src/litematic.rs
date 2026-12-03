use std::path::Path;

use glam::{IVec3, UVec3};
use litestudio_nbt::{self as nbt, Compound, CompoundExt, List, Tag};

use crate::{BlockBox, BlockState, COORD_LIMIT, Error, Result, bits};

/// Largest region volume accepted when reading a file, in blocks (air
/// included): 512 Mi, i.e. 2 GiB of unpacked palette indices.
pub const MAX_REGION_VOLUME: u64 = 1 << 29;

/// Litematica format version written by Litematica for MC 1.20.5+.
pub const DEFAULT_VERSION: i32 = 7;
pub const DEFAULT_SUB_VERSION: i32 = 1;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Metadata {
    pub name: String,
    pub author: String,
    pub description: String,
    pub time_created: i64,
    pub time_modified: i64,
    pub preview: Option<Vec<i32>>,
    /// Keys we do not interpret, preserved on write.
    pub extra: Compound,
}

/// A Litematica sub-region with a dense block array.
#[derive(Debug, Clone)]
pub struct Region {
    pub name: String,
    /// `Position` corner (schematic coordinates).
    pub position: IVec3,
    /// Signed `Size`; no component is zero.
    pub size: IVec3,
    pub palette: Vec<BlockState>,
    /// Palette indices, `index = (y * dz + z) * dx + x` relative to the min corner.
    pub blocks: Vec<u32>,
    pub tile_entities: Vec<Compound>,
    pub entities: Vec<Compound>,
    pub block_ticks: Vec<Compound>,
    pub fluid_ticks: Vec<Compound>,
}

impl Region {
    /// Empty (all-air) region with min corner `min` and positive `dims`.
    pub fn new(name: impl Into<String>, min: IVec3, dims: UVec3) -> Self {
        let n = (dims.x as usize) * (dims.y as usize) * (dims.z as usize);
        Self {
            name: name.into(),
            position: min,
            size: dims.as_ivec3(),
            palette: vec![BlockState::air()],
            blocks: vec![0; n],
            tile_entities: Vec::new(),
            entities: Vec::new(),
            block_ticks: Vec::new(),
            fluid_ticks: Vec::new(),
        }
    }

    pub fn dims(&self) -> UVec3 {
        unsigned_abs(self.size)
    }

    /// Min corner in schematic coordinates.
    pub fn min_corner(&self) -> IVec3 {
        let s = self.size;
        IVec3::new(
            if s.x > 0 { self.position.x } else { self.position.x + s.x + 1 },
            if s.y > 0 { self.position.y } else { self.position.y + s.y + 1 },
            if s.z > 0 { self.position.z } else { self.position.z + s.z + 1 },
        )
    }

    pub fn bounds(&self) -> BlockBox {
        BlockBox::from_min_size(self.min_corner(), self.dims().as_ivec3())
    }

    pub fn volume(&self) -> usize {
        self.blocks.len()
    }

    #[inline]
    pub fn index(&self, local: UVec3) -> usize {
        let d = self.dims();
        ((local.y as usize * d.z as usize) + local.z as usize) * d.x as usize + local.x as usize
    }

    pub fn non_air_count(&self) -> usize {
        let air: Vec<bool> = self.palette.iter().map(BlockState::is_air).collect();
        self.blocks.iter().filter(|&&i| !air[i as usize]).count()
    }

    fn from_nbt(name: &str, c: &Compound) -> Result<Self> {
        let position = int_vec3(name, c, "Position")?;
        let size = int_vec3(name, c, "Size")?;
        let volume = checked_volume(name, position, size)?;
        let palette = c.list("BlockStatePalette")?.compounds().map(BlockState::from_nbt).collect::<Result<Vec<_>>>()?;
        if palette.is_empty() {
            return Err(Error::Format(format!("region `{name}` has an empty palette")));
        }
        let nbits = bits::bits_for_palette(palette.len());
        let blocks = bits::unpack(c.long_array("BlockStates")?, volume, nbits)
            .ok_or_else(|| Error::Format(format!("region `{name}`: BlockStates has the wrong length")))?;
        if let Some(bad) = blocks.iter().find(|&&i| i as usize >= palette.len()) {
            return Err(Error::Format(format!("region `{name}`: palette index {bad} out of range")));
        }
        let compounds = |key: &str| -> Vec<Compound> {
            c.get(key).and_then(Tag::as_list).map(|l| l.compounds().cloned().collect()).unwrap_or_default()
        };
        Ok(Self {
            name: name.to_owned(),
            position,
            size,
            palette,
            blocks,
            tile_entities: compounds("TileEntities"),
            entities: compounds("Entities"),
            block_ticks: compounds("PendingBlockTicks"),
            fluid_ticks: compounds("PendingFluidTicks"),
        })
    }

    fn to_nbt(&self) -> Compound {
        let vec3 = |v: IVec3| {
            let mut c = Compound::new();
            c.insert("x".into(), Tag::Int(v.x));
            c.insert("y".into(), Tag::Int(v.y));
            c.insert("z".into(), Tag::Int(v.z));
            Tag::Compound(c)
        };
        let nbits = bits::bits_for_palette(self.palette.len());
        let mut c = Compound::new();
        c.insert("Position".into(), vec3(self.position));
        c.insert("Size".into(), vec3(self.size));
        c.insert(
            "BlockStatePalette".into(),
            Tag::List(List::of_compounds(self.palette.iter().map(BlockState::to_nbt))),
        );
        c.insert("Entities".into(), Tag::List(List::of_compounds(self.entities.iter().cloned())));
        c.insert("TileEntities".into(), Tag::List(List::of_compounds(self.tile_entities.iter().cloned())));
        c.insert("PendingBlockTicks".into(), Tag::List(List::of_compounds(self.block_ticks.iter().cloned())));
        c.insert("PendingFluidTicks".into(), Tag::List(List::of_compounds(self.fluid_ticks.iter().cloned())));
        c.insert("BlockStates".into(), Tag::LongArray(bits::pack(&self.blocks, nbits)));
        c
    }
}

/// `|v|` per component, without overflow on `i32::MIN`.
fn unsigned_abs(v: IVec3) -> UVec3 {
    UVec3::new(v.x.unsigned_abs(), v.y.unsigned_abs(), v.z.unsigned_abs())
}

/// Read an `{x, y, z}` compound of integers that must fit in an `i32`.
fn int_vec3(name: &str, c: &Compound, key: &str) -> Result<IVec3> {
    let v = c.compound(key)?;
    let axis = |a: &str| -> Result<i32> {
        let n = v.int(a)?;
        i32::try_from(n).map_err(|_| Error::Format(format!("region `{name}`: {key}.{a} = {n} is out of range")))
    };
    Ok(IVec3::new(axis("x")?, axis("y")?, axis("z")?))
}

/// Check a region's `Position` and `Size` against the coordinate limit
/// ([`COORD_LIMIT`]) and the volume budget ([`MAX_REGION_VOLUME`]); returns
/// the region's volume.
fn checked_volume(name: &str, position: IVec3, size: IVec3) -> Result<usize> {
    if size.cmpeq(IVec3::ZERO).any() {
        return Err(Error::Format(format!("region `{name}` has a zero dimension")));
    }
    let limit = i64::from(COORD_LIMIT);
    for axis in 0..3 {
        let (p, s) = (i64::from(position[axis]), i64::from(size[axis]));
        let (lo, hi) = if s > 0 { (p, p + s - 1) } else { (p + s + 1, p) };
        if lo < -limit || hi >= limit {
            return Err(Error::Format(format!(
                "region `{name}` spans {lo}..={hi} on axis {}, beyond the supported coordinates (±{COORD_LIMIT})",
                ["x", "y", "z"][axis]
            )));
        }
    }
    let d = unsigned_abs(size).as_u64vec3();
    let volume = d.x.checked_mul(d.y).and_then(|v| v.checked_mul(d.z)).filter(|&v| v <= MAX_REGION_VOLUME);
    volume.map(|v| v as usize).ok_or_else(|| {
        Error::Format(format!(
            "region `{name}` is {}x{}x{} blocks, more than the supported {MAX_REGION_VOLUME} blocks",
            d.x, d.y, d.z
        ))
    })
}

/// A whole `.litematic` file.
#[derive(Debug, Clone)]
pub struct Litematic {
    pub version: i32,
    pub sub_version: Option<i32>,
    /// Minecraft data version the blocks are written for. Keep the source's
    /// value when deriving files: Litematica runs DataFixers based on it.
    pub data_version: i32,
    pub metadata: Metadata,
    pub regions: Vec<Region>,
}

impl Litematic {
    pub fn read(path: impl AsRef<Path>) -> Result<Self> {
        let (_, root) = nbt::read_file(path)?;
        Self::from_nbt(&root)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let (_, root) = nbt::from_bytes(bytes)?;
        Self::from_nbt(&root)
    }

    pub fn from_nbt(root: &Compound) -> Result<Self> {
        let meta = root.compound("Metadata")?;
        let s = |k: &str| meta.get(k).and_then(Tag::as_str).unwrap_or_default().to_owned();
        let i = |k: &str| meta.get(k).and_then(Tag::as_i64).unwrap_or_default();
        const KNOWN: [&str; 10] = [
            "Name",
            "Author",
            "Description",
            "TimeCreated",
            "TimeModified",
            "PreviewImageData",
            "RegionCount",
            "TotalBlocks",
            "TotalVolume",
            "EnclosingSize",
        ];
        let metadata = Metadata {
            name: s("Name"),
            author: s("Author"),
            description: s("Description"),
            time_created: i("TimeCreated"),
            time_modified: i("TimeModified"),
            preview: match meta.get("PreviewImageData") {
                Some(Tag::IntArray(v)) => Some(v.clone()),
                _ => None,
            },
            extra: meta
                .iter()
                .filter(|(k, _)| !KNOWN.contains(&k.as_str()))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        };
        let regions = root
            .compound("Regions")?
            .iter()
            .map(|(name, tag)| {
                let c = tag.as_compound().ok_or_else(|| Error::Format(format!("region `{name}` is not a compound")))?;
                Region::from_nbt(name, c)
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            version: root.int("Version")? as i32,
            sub_version: root.get("SubVersion").and_then(Tag::as_i64).map(|v| v as i32),
            data_version: root.int("MinecraftDataVersion")? as i32,
            metadata,
            regions,
        })
    }

    pub fn to_nbt(&self) -> Compound {
        let enclosing = self.enclosing_box();
        let size = enclosing.map_or(IVec3::ZERO, |b| b.size());
        let m = &self.metadata;
        let mut meta = Compound::new();
        meta.insert("Name".into(), Tag::String(m.name.clone()));
        meta.insert("Author".into(), Tag::String(m.author.clone()));
        meta.insert("Description".into(), Tag::String(m.description.clone()));
        meta.insert("RegionCount".into(), Tag::Int(self.regions.len() as i32));
        meta.insert("TimeCreated".into(), Tag::Long(m.time_created));
        meta.insert("TimeModified".into(), Tag::Long(m.time_modified));
        meta.insert(
            "TotalBlocks".into(),
            Tag::Int(self.regions.iter().map(Region::non_air_count).sum::<usize>() as i32),
        );
        meta.insert("TotalVolume".into(), Tag::Int(self.regions.iter().map(Region::volume).sum::<usize>() as i32));
        let mut enc = Compound::new();
        enc.insert("x".into(), Tag::Int(size.x));
        enc.insert("y".into(), Tag::Int(size.y));
        enc.insert("z".into(), Tag::Int(size.z));
        meta.insert("EnclosingSize".into(), Tag::Compound(enc));
        if let Some(p) = &m.preview {
            meta.insert("PreviewImageData".into(), Tag::IntArray(p.clone()));
        }
        meta.extend(m.extra.iter().map(|(k, v)| (k.clone(), v.clone())));

        let mut root = Compound::new();
        root.insert("MinecraftDataVersion".into(), Tag::Int(self.data_version));
        root.insert("Version".into(), Tag::Int(self.version));
        if let Some(sv) = self.sub_version {
            root.insert("SubVersion".into(), Tag::Int(sv));
        }
        root.insert("Metadata".into(), Tag::Compound(meta));
        let regions = self.regions.iter().map(|r| (r.name.clone(), Tag::Compound(r.to_nbt()))).collect();
        root.insert("Regions".into(), Tag::Compound(regions));
        root
    }

    pub fn write(&self, path: impl AsRef<Path>) -> Result<()> {
        if self.regions.is_empty() {
            return Err(Error::Format("a schematic needs at least one region".into()));
        }
        nbt::write_file(path, &self.to_nbt(), nbt::Compression::Gzip)?;
        Ok(())
    }

    pub fn enclosing_box(&self) -> Option<BlockBox> {
        self.regions.iter().map(Region::bounds).reduce(|a, b| a.union(&b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Litematic {
        let mut region = Region::new("r", IVec3::ZERO, UVec3::new(2, 1, 1));
        region.palette.push(BlockState::simple("stone"));
        region.blocks = vec![1, 0];
        Litematic {
            version: DEFAULT_VERSION,
            sub_version: Some(DEFAULT_SUB_VERSION),
            data_version: 1,
            metadata: Metadata::default(),
            regions: vec![region],
        }
    }

    /// The NBT of `sample()` with its region compound edited by `edit`.
    fn read_edited(edit: impl FnOnce(&mut Compound)) -> Result<Litematic> {
        let mut root = sample().to_nbt();
        let regions = root.get_mut("Regions").and_then(Tag::as_compound_mut).unwrap();
        edit(regions.get_mut("r").and_then(Tag::as_compound_mut).unwrap());
        Litematic::from_nbt(&root)
    }

    fn set_vec3(region: &mut Compound, key: &str, x: Tag, y: Tag, z: Tag) {
        let v = region.get_mut(key).and_then(Tag::as_compound_mut).unwrap();
        v.insert("x".into(), x);
        v.insert("y".into(), y);
        v.insert("z".into(), z);
    }

    fn format_error(r: Result<Litematic>) -> String {
        match r {
            Err(Error::Format(m)) => m,
            other => panic!("expected a format error, got {other:?}"),
        }
    }

    #[test]
    fn sample_reads_back() {
        let lit = read_edited(|_| {}).unwrap();
        assert_eq!(lit.regions[0].blocks, vec![1, 0]);
    }

    #[test]
    fn size_of_i32_min_is_rejected() {
        let r = read_edited(|c| set_vec3(c, "Size", Tag::Int(i32::MIN), Tag::Int(1), Tag::Int(1)));
        assert!(format_error(r).contains("beyond the supported coordinates"));
    }

    #[test]
    fn huge_size_is_rejected_before_allocating() {
        let big = Tag::Int(1 << 19);
        let r = read_edited(|c| set_vec3(c, "Size", big.clone(), big.clone(), big));
        assert!(format_error(r).contains("more than the supported"));
        // Far beyond the budget, with every corner inside the coordinate limit.
        let r = read_edited(|c| set_vec3(c, "Size", Tag::Int(-(1 << 20)), Tag::Int(1 << 20), Tag::Int(1 << 20)));
        assert!(matches!(r, Err(Error::Format(_))));
    }

    #[test]
    fn out_of_range_positions_are_rejected() {
        let r = read_edited(|c| set_vec3(c, "Position", Tag::Int(COORD_LIMIT - 1), Tag::Int(0), Tag::Int(0)));
        assert!(format_error(r).contains("beyond the supported coordinates"), "position + size overflows the limit");
        let r = read_edited(|c| set_vec3(c, "Position", Tag::Int(0), Tag::Int(i32::MAX), Tag::Int(0)));
        assert!(matches!(r, Err(Error::Format(_))));
        let r = read_edited(|c| set_vec3(c, "Position", Tag::Long(1 << 32), Tag::Int(0), Tag::Int(0)));
        assert!(format_error(r).contains("out of range"), "a long is not truncated");
        let r = read_edited(|c| set_vec3(c, "Position", Tag::Int(-COORD_LIMIT), Tag::Int(0), Tag::Int(0)));
        assert!(r.is_ok());
    }

    #[test]
    fn wrong_block_states_length_is_rejected() {
        let r = read_edited(|c| {
            c.insert("BlockStates".into(), Tag::LongArray(vec![0; 3]));
        });
        assert!(format_error(r).contains("wrong length"));
    }
}
