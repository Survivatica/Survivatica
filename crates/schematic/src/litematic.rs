use std::path::Path;

use glam::{IVec3, UVec3};
use litestudio_nbt::{self as nbt, Compound, CompoundExt, List, Tag};

use crate::{BlockBox, BlockState, Error, Result, bits};

/// Litematica format version written by Litematica for MC 1.20.5+.
pub const DEFAULT_VERSION: i32 = 7;
pub const DEFAULT_SUB_VERSION: i32 = 1;

#[derive(Debug, Clone, Default)]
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
        self.size.abs().as_uvec3()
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
        let vec3 = |key: &str| -> Result<IVec3> {
            let v = c.compound(key)?;
            Ok(IVec3::new(v.int("x")? as i32, v.int("y")? as i32, v.int("z")? as i32))
        };
        let position = vec3("Position")?;
        let size = vec3("Size")?;
        if size.cmpeq(IVec3::ZERO).any() {
            return Err(Error::Format(format!("region `{name}` has a zero dimension")));
        }
        let palette = c.list("BlockStatePalette")?.compounds().map(BlockState::from_nbt).collect::<Result<Vec<_>>>()?;
        if palette.is_empty() {
            return Err(Error::Format(format!("region `{name}` has an empty palette")));
        }
        let d = size.abs().as_uvec3();
        let volume = d.x as usize * d.y as usize * d.z as usize;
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
