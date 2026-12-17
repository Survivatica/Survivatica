//! Smart interior removal: find the inside of the buildings of a schematic
//! (furniture, inner walls, floors between storeys, stairs...) and empty it,
//! keeping only their shell, while leaving alone the big halls that open
//! wide onto the outside (a throne room under arches, a market hall).
//!
//! How it works:
//! 1. **Blocks**: every block either closes a space (walls, glass, panes,
//!    doors, fences, slabs, furniture...) or lets it through (air, water,
//!    torches, flowers, carpets...). Closing blocks are *structure* (full
//!    blocks: walls, floors, roofs) or *light* (slabs, stairs, fences,
//!    panes, doors, beds, chests, crafting tables, bookshelves...).
//! 2. **Outside**: a cube probe of side `opening` moves through the
//!    non-closing cells from around the schematic; everything it covers is
//!    outside, and so is every cell open to the sky (no roof above). A
//!    doorway or a window smaller than the probe stops it: what lies behind
//!    is inside. A hall with an opening at least as big as the probe is
//!    outside, so it is kept.
//! 3. **Cavities**: the non-closing cells the outside did not reach, cut
//!    into connected cavities. A cavity sealed or behind small openings is
//!    a room; a small cavity with a wide mouth (between pillars, a window
//!    recess, under a table in a hall) belongs to the outside.
//! 4. **Shell**: blocks within `shell` blocks of the outside (cube
//!    distance, diagonals count) are never removed.
//! 5. **Zones**: rooms joined by light blocks (doors, stairs, furniture)
//!    form one zone, usually one building. A zone is *unsure* when it is
//!    very large (a closed hall?) or has openings close to the probe size.
//! 6. **Removal** (for the chosen zones): every block inside the zone goes,
//!    and so do the structure blocks between two parts of the zones (inner
//!    walls, floors between storeys) up to `inner_thickness` thick, again
//!    and again until nothing changes (pillars, junctions). The lowest
//!    floor stays: it has the ground under it, not the inside. Entities
//!    (item frames, armour stands, paintings) inside go too.

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};

use glam::IVec3;
use litestudio_materials::BlockCatalog;
use litestudio_schematic::{BlockBox, BlockState, Structure};
use litestudio_upscale::{Cat, classify};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Config {
    /// Smallest opening (side of a cube, in blocks) through which a space
    /// counts as outside: halls opening at least this wide are kept.
    pub opening: u8,
    /// Thickness of the shell kept against the outside.
    pub shell: u8,
    /// Remove the walls between rooms.
    pub inner_walls: bool,
    /// Remove the floors between storeys.
    pub floors: bool,
    /// Thickest inner wall or floor removed.
    pub inner_thickness: u8,
    /// Zones with at least this many cells of air are unsure (a closed hall?).
    pub large_room: u32,
    /// Keep chests, barrels, furnaces... and their contents.
    pub keep_containers: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            opening: 3,
            shell: 1,
            inner_walls: true,
            floors: true,
            inner_thickness: 2,
            large_room: 3000,
            keep_containers: false,
        }
    }
}

impl Config {
    fn clamped(&self) -> Self {
        Self {
            opening: self.opening.clamp(1, 12),
            shell: self.shell.clamp(1, 4),
            inner_thickness: self.inner_thickness.clamp(1, 4),
            large_room: self.large_room.max(1),
            ..*self
        }
    }
}

/// Cavities smaller than this are never rooms.
pub const MIN_ROOM: u32 = 4;
/// Cells of a cavity per face opening onto the outside: below `NOOK_RATIO`
/// the cavity is part of the outside, from `SURE_RATIO` on it is surely a
/// room, unsure in between.
const NOOK_RATIO: u32 = 3;
const SURE_RATIO: u32 = 8;

/// Grids larger than this are refused (about 3 bytes per cell, plus the
/// cells of the zones).
pub const MAX_CELLS: u64 = 400_000_000;

/// Why a zone is not removed without asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Doubt {
    /// Very large: could be a closed hall worth keeping.
    Large,
    /// Its openings onto the outside are wide for its size: a recess, a
    /// covered passage or a hall entered through a narrow arch?
    Opening,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Zone {
    /// Box around its air and light blocks.
    pub bounds: BlockBox,
    /// Cells of air (and water) inside.
    pub volume: u32,
    /// Faces of its air opening onto the outside (0: sealed).
    pub openings: u32,
    /// Blocks removed with it when every zone is removed.
    pub blocks: u32,
    pub doubt: Option<Doubt>,
    /// One of its cells: identifies the zone across analyses with the same settings.
    pub anchor: IVec3,
}

impl Zone {
    pub fn is_sure(&self) -> bool {
        self.doubt.is_none()
    }
}

/// A large space under a roof reached by the probe: kept, shown to reassure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hall {
    pub bounds: BlockBox,
    pub volume: u32,
}

#[derive(Debug, Clone, Default)]
pub struct Removal {
    /// One flag per block of the structure.
    pub remove: Vec<bool>,
    pub removed: usize,
    /// One flag per entity of the structure.
    pub remove_entities: Vec<bool>,
    pub entities_removed: usize,
}

impl Removal {
    /// The structure without the removed blocks and entities.
    pub fn kept(&self, s: &Structure) -> Structure {
        let mut out = s.clone();
        out.retain_blocks(|i| !self.remove[i]);
        let mut i = 0;
        out.entities.retain(|_| (!self.remove_entities[i], i += 1).0);
        out
    }

    /// Only the removed blocks and entities.
    pub fn removed_only(&self, s: &Structure) -> Structure {
        let mut out = s.clone();
        out.retain_blocks(|i| self.remove[i]);
        let mut i = 0;
        out.entities.retain(|_| (self.remove_entities[i], i += 1).0);
        out
    }
}

// Cell kinds (low bits of `kind`).
const AIR: u8 = 0;
const FLUID: u8 = 1;
/// Lets space through, removed with the inside (torches, carpets, flowers...).
const DECOR: u8 = 2;
/// Closes a space, removed with the inside (slabs, stairs, doors, furniture...).
const LIGHT: u8 = 3;
/// Closes a space, part of walls and floors (full blocks).
const STRUCT: u8 = 4;
const KIND: u8 = 7;
/// Block with contents (chest, barrel...).
const CONTAINER: u8 = 8;

fn closes(k: u8) -> bool {
    k & KIND >= LIGHT
}

fn passable(k: u8) -> bool {
    k & KIND <= DECOR
}

/// Removed with the inside when it is in it.
fn removable(k: u8) -> bool {
    !matches!(k & KIND, AIR | FLUID)
}

// Flags.
const OUTSIDE: u8 = 1;
const SKY: u8 = 2;
const SHELL: u8 = 4;
const SEEN: u8 = 8;
const PROBE: u8 = 16;
/// Air of a room.
const ROOM: u8 = 32;
/// In a zone (its label is in `labels`).
const ZONE: u8 = 64;
/// Structure removed between two parts of a zone.
const ERODED: u8 = 128;

/// Full blocks that are furniture, not walls.
fn is_furniture(name: &str) -> bool {
    name.ends_with("shulker_box")
        || name.ends_with("anvil")
        || name.ends_with("cauldron")
        || name.ends_with("_shelf")
        || matches!(
            name,
            "bookshelf"
                | "chiseled_bookshelf"
                | "crafting_table"
                | "cartography_table"
                | "fletching_table"
                | "smithing_table"
                | "loom"
                | "note_block"
                | "jukebox"
                | "chest"
                | "trapped_chest"
                | "ender_chest"
                | "barrel"
                | "furnace"
                | "smoker"
                | "blast_furnace"
                | "enchanting_table"
                | "lectern"
                | "grindstone"
                | "stonecutter"
                | "composter"
                | "brewing_stand"
                | "bell"
                | "beehive"
                | "dispenser"
                | "dropper"
                | "crafter"
                | "decorated_pot"
                | "respawn_anchor"
                | "lodestone"
                | "conduit"
                | "campfire"
                | "soul_campfire"
        )
}

/// Kind of a block state for the analysis.
fn kind_of(s: &BlockState, catalog: &BlockCatalog) -> u8 {
    let name = s.name();
    if matches!(name, "structure_void" | "light") || s.is_air() {
        return AIR;
    }
    let info = classify(s, catalog);
    match info.cat {
        Cat::Air => AIR,
        Cat::Fluid => FLUID,
        Cat::Decor => DECOR,
        // Tall plants.
        Cat::Multi if !name.ends_with("_door") && !name.ends_with("_bed") => DECOR,
        Cat::Line | Cat::Multi => LIGHT,
        Cat::Solid if info.octs == 0xFF && !is_furniture(name) => STRUCT,
        Cat::Solid => LIGHT,
    }
}

/// Multiplicative hash for cell indices (the std hasher is slow for millions of them).
#[derive(Default)]
struct CellHasher(u64);

impl Hasher for CellHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(5) ^ u64::from(b)).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
        }
    }

    fn write_u32(&mut self, v: u32) {
        self.0 = (u64::from(v) ^ 0x9e37_79b9_7f4a_7c15).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

/// Zone of the cells of a zone.
type Labels = HashMap<u32, u32, BuildHasherDefault<CellHasher>>;

/// One bit per cell.
struct Bits(Vec<u64>);

impl Bits {
    fn new(n: usize) -> Self {
        Self(vec![0; n.div_ceil(64)])
    }

    fn get(&self, i: usize) -> bool {
        self.0[i / 64] >> (i % 64) & 1 != 0
    }

    fn set(&mut self, i: usize) {
        self.0[i / 64] |= 1 << (i % 64);
    }
}

/// Dense grid over the schematic bounds plus a margin of outside.
#[derive(Debug, Clone, Default)]
struct Grid {
    min: IVec3,
    dx: usize,
    dy: usize,
    dz: usize,
}

impl Grid {
    fn len(&self) -> usize {
        self.dx * self.dy * self.dz
    }

    fn layer(&self) -> usize {
        self.dx * self.dz
    }

    fn dims(&self) -> [usize; 3] {
        [self.dx, self.dy, self.dz]
    }

    /// Step between neighbours along an axis.
    fn stride(&self, axis: usize) -> usize {
        [1, self.layer(), self.dx][axis]
    }

    fn at(&self, c: [usize; 3]) -> usize {
        (c[1] * self.dz + c[2]) * self.dx + c[0]
    }

    fn index(&self, p: IVec3) -> usize {
        let l = (p - self.min).as_uvec3();
        self.at([l.x as usize, l.y as usize, l.z as usize])
    }

    fn get(&self, p: IVec3) -> Option<usize> {
        let l = p - self.min;
        (l.cmpge(IVec3::ZERO).all() && (l.x as usize) < self.dx && (l.y as usize) < self.dy && (l.z as usize) < self.dz)
            .then(|| self.index(p))
    }

    fn xyz(&self, i: usize) -> [usize; 3] {
        [i % self.dx, i / self.layer(), (i / self.dx) % self.dz]
    }

    fn pos(&self, i: usize) -> IVec3 {
        let [x, y, z] = self.xyz(i);
        self.min + IVec3::new(x as i32, y as i32, z as i32)
    }

    /// The 6 face neighbours of `i` inside the grid.
    fn neighbours(&self, i: usize, mut f: impl FnMut(usize)) {
        let [x, y, z] = self.xyz(i);
        if x > 0 {
            f(i - 1);
        }
        if x + 1 < self.dx {
            f(i + 1);
        }
        if z > 0 {
            f(i - self.dx);
        }
        if z + 1 < self.dz {
            f(i + self.dx);
        }
        if y > 0 {
            f(i - self.layer());
        }
        if y + 1 < self.dy {
            f(i + self.layer());
        }
    }

    /// Call `f(first cell, stride, length)` for every line along `axis` in
    /// the box `[lo, hi)` (grid coordinates).
    fn lines(&self, axis: usize, lo: [usize; 3], hi: [usize; 3], mut f: impl FnMut(usize, usize, usize)) {
        let (a, b) = match axis {
            0 => (1, 2),
            1 => (0, 2),
            _ => (0, 1),
        };
        let stride = self.stride(axis);
        for u in lo[a]..hi[a] {
            for v in lo[b]..hi[b] {
                let mut c = lo;
                c[a] = u;
                c[b] = v;
                f(self.at(c), stride, hi[axis] - lo[axis]);
            }
        }
    }
}

fn check(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) { Err("analysis cancelled".into()) } else { Ok(()) }
}

/// Mark (non-zero) the cells within `r` of a marked cell along `axis`:
/// forward only, or both ways.
fn dilate(g: &Grid, mask: &mut [u8], axis: usize, r: usize, both: bool) {
    if r == 0 {
        return;
    }
    let mut line = Vec::new();
    g.lines(axis, [0; 3], g.dims(), |s, stride, len| {
        line.clear();
        line.extend((0..len).map(|k| mask[s + k * stride] != 0));
        let mut last: Option<usize> = None;
        for k in 0..len {
            if line[k] {
                last = Some(k);
            } else if last.is_some_and(|p| k - p <= r) {
                mask[s + k * stride] = 1;
            }
        }
        if both {
            last = None;
            for k in (0..len).rev() {
                if line[k] {
                    last = Some(k);
                } else if last.is_some_and(|p| p - k <= r) {
                    mask[s + k * stride] = 1;
                }
            }
        }
    });
}

#[derive(Debug, Clone, Default)]
pub struct Analysis {
    pub zones: Vec<Zone>,
    pub halls: Vec<Hall>,
    /// Cells of the outside under a roof (covered by the probe).
    pub covered_cells: u64,
    cfg: Config,
    grid: Grid,
    kind: Vec<u8>,
    flags: Vec<u8>,
    labels: Labels,
    /// Grid cell of every block of the structure.
    block_cells: Vec<u32>,
}

impl Analysis {
    /// The default choice: sure zones go, unsure ones stay.
    pub fn default_removal(&self, s: &Structure) -> Removal {
        self.removal(s, |z| self.zones[z].is_sure())
    }

    /// What goes when the zones for which `include(zone index)` is true are removed.
    pub fn removal(&self, s: &Structure, include: impl Fn(usize) -> bool) -> Removal {
        let included: Vec<bool> = (0..self.zones.len()).map(include).collect();
        let mut inside = self.base_inside(&included);
        self.erode(&mut inside, &included, None);
        self.removal_from(s, &inside)
    }

    /// The zone at (or right next to) a position, e.g. a block clicked in the 3D view.
    pub fn zone_at(&self, p: IVec3) -> Option<usize> {
        let i = self.grid.get(p)?;
        if let Some(&z) = self.labels.get(&(i as u32)) {
            return Some(z as usize);
        }
        let mut found = None;
        self.grid.neighbours(i, |j| {
            if found.is_none() {
                found = self.labels.get(&(j as u32)).map(|&z| z as usize);
            }
        });
        found
    }

    fn removal_from(&self, s: &Structure, inside: &Bits) -> Removal {
        let keep_containers = self.cfg.keep_containers;
        let remove: Vec<bool> = self
            .block_cells
            .iter()
            .map(|&c| {
                let (c, k) = (c as usize, self.kind[c as usize]);
                inside.get(c) && removable(k) && !(keep_containers && k & CONTAINER != 0)
            })
            .collect();
        let removed = remove.iter().filter(|&&r| r).count();
        let remove_entities: Vec<bool> =
            s.entities.iter().map(|e| self.grid.get(e.pos.floor().as_ivec3()).is_some_and(|c| inside.get(c))).collect();
        let entities_removed = remove_entities.iter().filter(|&&r| r).count();
        Removal { remove, removed, remove_entities, entities_removed }
    }

    /// Cells of the included zones, before erosion.
    fn base_inside(&self, included: &[bool]) -> Bits {
        let mut inside = Bits::new(self.grid.len());
        for (&c, &z) in &self.labels {
            if included[z as usize] && self.flags[c as usize] & ERODED == 0 {
                inside.set(c as usize);
            }
        }
        inside
    }

    /// Take out the inner walls and floors of the included zones: runs of
    /// structure (not shell) up to `inner_thickness` long with the inside
    /// at both ends, until nothing changes. With `record`, the eroded cells
    /// join the zone they were removed from.
    fn erode(&self, inside: &mut Bits, included: &[bool], mut record: Option<&mut Labels>) {
        let g = &self.grid;
        let axes: Vec<usize> = [(0, self.cfg.inner_walls), (2, self.cfg.inner_walls), (1, self.cfg.floors)]
            .into_iter()
            .filter(|&(_, on)| on)
            .map(|(a, _)| a)
            .collect();
        if axes.is_empty() {
            return;
        }
        let t = usize::from(self.cfg.inner_thickness);
        // Boxes of the included zones, grown so that a run between two zones is seen whole.
        let dims = g.dims();
        let boxes: Vec<([usize; 3], [usize; 3])> = self
            .zones
            .iter()
            .zip(included)
            .filter(|(_, on)| **on)
            .map(|(z, _)| {
                let lo = (z.bounds.min - g.min).to_array();
                let hi = (z.bounds.max - g.min).to_array();
                let lo = std::array::from_fn(|a| (lo[a] as usize).saturating_sub(t + 1));
                let hi = std::array::from_fn(|a| (hi[a] as usize + t + 1).min(dims[a]));
                (lo, hi)
            })
            .collect();
        let candidate =
            |i: usize, inside: &Bits| self.kind[i] & KIND == STRUCT && self.flags[i] & SHELL == 0 && !inside.get(i);
        for _ in 0..64 {
            let mut changed = false;
            for &(lo, hi) in &boxes {
                for &axis in &axes {
                    let full = dims[axis];
                    g.lines(axis, lo, hi, |s, stride, len| {
                        // Position of the first cell of the line in the whole grid line.
                        let first = g.xyz(s)[axis];
                        let mut k = 0;
                        while k < len {
                            if !candidate(s + k * stride, inside) {
                                k += 1;
                                continue;
                            }
                            let a = k;
                            while k < len && candidate(s + k * stride, inside) {
                                k += 1;
                            }
                            // The cells just before and after the run (maybe outside the box).
                            let before = s + a * stride;
                            let bounded = k - a <= t
                                && first + a > 0
                                && first + k < full
                                && inside.get(before - stride)
                                && inside.get(s + k * stride);
                            if bounded {
                                let owner = (before - stride) as u32;
                                for m in a..k {
                                    let c = s + m * stride;
                                    inside.set(c);
                                    if let Some(eroded) = record.as_mut() {
                                        let z = self.labels.get(&owner).or_else(|| eroded.get(&owner)).copied();
                                        if let Some(z) = z {
                                            eroded.insert(c as u32, z);
                                        }
                                    }
                                }
                                changed = true;
                            }
                        }
                    });
                }
            }
            if !changed {
                break;
            }
        }
    }
}

/// Find the interiors of `s` (see the crate docs). Out-of-range settings are clamped.
pub fn analyse(s: &Structure, cfg: &Config, cancel: &AtomicBool) -> Result<Analysis, String> {
    let cfg = cfg.clamped();
    let k = usize::from(cfg.opening);
    let Some(bounds) = s.content_bounds() else { return Ok(Analysis { cfg, ..Analysis::default() }) };
    let pad = k as i32 + 1;
    let size = bounds.max.as_i64vec3() - bounds.min.as_i64vec3() + 2 * i64::from(pad);
    let cells = (size.x as u64).checked_mul(size.y as u64).and_then(|c| c.checked_mul(size.z as u64));
    if cells.is_none_or(|c| c > MAX_CELLS) {
        let b = bounds.size();
        return Err(format!("schematic too large to analyze ({} × {} × {} blocks)", b.x, b.y, b.z));
    }
    let g = Grid { min: bounds.min - IVec3::splat(pad), dx: size.x as usize, dy: size.y as usize, dz: size.z as usize };
    let n = g.len();
    let catalog = BlockCatalog::embedded();
    let kinds: Vec<u8> = s.palette.iter().map(|b| kind_of(b, catalog)).collect();
    let with_entity: HashSet<IVec3> = s.tile_entities.iter().map(|t| t.pos).collect();
    let mut kind = vec![AIR; n];
    let mut block_cells = Vec::with_capacity(s.positions.len());
    for (&p, &st) in s.positions.iter().zip(&s.states) {
        let i = g.index(p);
        let mut k = kinds[st as usize];
        if with_entity.contains(&p) && closes(k) {
            // Chests, furnaces, spawners...: furniture, not walls.
            k = LIGHT | CONTAINER;
        }
        kind[i] = k;
        block_cells.push(i as u32);
    }
    drop(with_entity);
    check(cancel)?;

    // 1. The probe: largest free cube anchored at each cell (min corner),
    //    capped at `k`, then flood the anchors that fit it from the margin.
    let mut flags = vec![0u8; n];
    let mut buf = vec![0u8; n];
    let (dx, dz, layer) = (g.dx, g.dz, g.layer());
    let k8 = k as u8;
    for y in (0..g.dy).rev() {
        for z in (0..dz).rev() {
            for x in (0..dx).rev() {
                let i = (y * dz + z) * dx + x;
                if closes(kind[i]) {
                    continue;
                }
                let (hx, hy, hz) = (x + 1 < dx, y + 1 < g.dy, z + 1 < dz);
                let at = |ok: bool, j: usize| if ok { buf[j] } else { 0 };
                let m = at(hx, i + 1)
                    .min(at(hy, i + layer))
                    .min(at(hz, i + dx))
                    .min(at(hx && hy, i + 1 + layer))
                    .min(at(hx && hz, i + 1 + dx))
                    .min(at(hy && hz, i + dx + layer))
                    .min(at(hx && hy && hz, i + 1 + dx + layer));
                buf[i] = (m + 1).min(k8);
            }
        }
    }
    check(cancel)?;
    // Breadth first: the queue stays as small as the front, not the volume.
    let mut stack: VecDeque<u32> = VecDeque::from([0]);
    flags[0] |= PROBE;
    while let Some(i) = stack.pop_front() {
        g.neighbours(i as usize, |j| {
            if flags[j] & PROBE == 0 && buf[j] >= k8 {
                flags[j] |= PROBE;
                stack.push_back(j as u32);
            }
        });
    }
    check(cancel)?;
    // Covered: inside a cube anchored at a reached cell.
    for (b, f) in buf.iter_mut().zip(&mut flags) {
        *b = u8::from(*f & PROBE != 0);
        *f &= !PROBE;
    }
    for axis in 0..3 {
        dilate(&g, &mut buf, axis, k - 1, false);
    }
    check(cancel)?;

    // Open to the sky: no closing block above.
    for z in 0..dz {
        for x in 0..dx {
            for y in (0..g.dy).rev() {
                let i = (y * dz + z) * dx + x;
                if closes(kind[i]) {
                    break;
                }
                flags[i] |= SKY;
            }
        }
    }
    let mut covered_cells = 0;
    for (f, &b) in flags.iter_mut().zip(&buf) {
        if b != 0 || *f & SKY != 0 {
            *f |= OUTSIDE;
        }
        if b != 0 && *f & SKY == 0 {
            covered_cells += 1;
        }
    }
    check(cancel)?;

    // Halls kept: big covered spaces under a roof, in the schematic (the
    // margin under a build is roofed too).
    let roofed = |i: usize, flags: &[u8]| flags[i] & (OUTSIDE | SKY | SEEN) == OUTSIDE && bounds.contains(g.pos(i));
    let hall_min = (cfg.large_room / 4).max(64);
    let mut halls = Vec::new();
    for i in 0..n {
        if !roofed(i, &flags) {
            continue;
        }
        let (mut volume, mut b) = (0u32, BlockBox::new(g.pos(i), g.pos(i) + IVec3::ONE));
        flags[i] |= SEEN;
        stack.push_back(i as u32);
        while let Some(c) = stack.pop_front() {
            volume += 1;
            let p = g.pos(c as usize);
            b = BlockBox::new(b.min.min(p), b.max.max(p + IVec3::ONE));
            g.neighbours(c as usize, |j| {
                if roofed(j, &flags) {
                    flags[j] |= SEEN;
                    stack.push_back(j as u32);
                }
            });
        }
        // Not the whole outside under arches and bridges: a room-like space.
        if volume >= hall_min && u64::from(volume) * 5 >= b.volume() {
            halls.push(Hall { bounds: b, volume });
        }
    }
    halls.sort_by_key(|h| std::cmp::Reverse(h.volume));
    check(cancel)?;

    // 2. Cavities: what the outside did not reach. Small ones with a wide
    //    mouth join the outside; the others are rooms.
    let mut cavity: Vec<u32> = Vec::new();
    for i in 0..n {
        if flags[i] & (OUTSIDE | SEEN) != 0 || !passable(kind[i]) {
            continue;
        }
        cavity.clear();
        let mut faces = 0u32;
        flags[i] |= SEEN;
        stack.push_back(i as u32);
        while let Some(c) = stack.pop_front() {
            cavity.push(c);
            g.neighbours(c as usize, |j| {
                if flags[j] & OUTSIDE != 0 {
                    faces += 1;
                } else if flags[j] & SEEN == 0 && passable(kind[j]) {
                    flags[j] |= SEEN;
                    stack.push_back(j as u32);
                }
            });
        }
        let cells = cavity.len() as u32;
        let mark = if faces > 0 && (cells < MIN_ROOM || cells < NOOK_RATIO * faces) {
            OUTSIDE
        } else if cells >= MIN_ROOM {
            ROOM
        } else {
            0 // a sealed pocket
        };
        for &c in &cavity {
            flags[c as usize] |= mark;
        }
    }
    drop(cavity);
    check(cancel)?;

    // 3. Shell: within `shell` of the outside.
    for (b, &f) in buf.iter_mut().zip(&flags) {
        *b = u8::from(f & OUTSIDE != 0);
    }
    for axis in 0..3 {
        dilate(&g, &mut buf, axis, usize::from(cfg.shell), true);
    }
    for ((f, &b), &k) in flags.iter_mut().zip(&buf).zip(&kind) {
        if b != 0 && !passable(k) {
            *f |= SHELL;
        }
    }
    drop(buf);
    check(cancel)?;

    // 4. Zones: rooms and what joins them (light blocks, small pockets).
    let joins = |i: usize, flags: &[u8]| {
        flags[i] & (OUTSIDE | SHELL | ZONE) == 0 && (passable(kind[i]) || kind[i] & KIND == LIGHT)
    };
    let mut labels = Labels::default();
    let mut zones: Vec<Zone> = Vec::new();
    for i in 0..n {
        if flags[i] & (ROOM | ZONE) != ROOM {
            continue;
        }
        let id = zones.len() as u32;
        let p = g.pos(i);
        let mut zone = Zone {
            bounds: BlockBox::new(p, p + IVec3::ONE),
            volume: 0,
            openings: 0,
            blocks: 0,
            doubt: None,
            anchor: p,
        };
        flags[i] |= ZONE;
        stack.push_back(i as u32);
        while let Some(c) = stack.pop_front() {
            let c = c as usize;
            labels.insert(c as u32, id);
            let p = g.pos(c);
            zone.bounds = BlockBox::new(zone.bounds.min.min(p), zone.bounds.max.max(p + IVec3::ONE));
            let air = passable(kind[c]);
            zone.volume += u32::from(air);
            g.neighbours(c, |j| {
                if air && flags[j] & OUTSIDE != 0 {
                    zone.openings += 1;
                } else if joins(j, &flags) {
                    flags[j] |= ZONE;
                    stack.push_back(j as u32);
                }
            });
        }
        if zone.volume >= cfg.large_room {
            zone.doubt = Some(Doubt::Large);
        } else if zone.volume < SURE_RATIO * zone.openings {
            zone.doubt = Some(Doubt::Opening);
        }
        zones.push(zone);
        if zones.len().is_multiple_of(64) {
            check(cancel)?;
        }
    }
    check(cancel)?;

    // 5. Everything removed: blocks per zone, and the zone of eroded cells.
    let mut a = Analysis { zones, halls, covered_cells, cfg, grid: g, kind, flags, labels, block_cells };
    let all = vec![true; a.zones.len()];
    let mut inside = a.base_inside(&all);
    let mut eroded = Labels::default();
    a.erode(&mut inside, &all, Some(&mut eroded));
    for (c, z) in eroded {
        a.flags[c as usize] |= ERODED | ZONE;
        a.labels.insert(c, z);
    }
    for &c in &a.block_cells {
        let c = c as usize;
        if inside.get(c)
            && removable(a.kind[c])
            && let Some(&z) = a.labels.get(&(c as u32))
        {
            a.zones[z as usize].blocks += 1;
        }
    }
    Ok(a)
}

#[cfg(test)]
mod tests;
