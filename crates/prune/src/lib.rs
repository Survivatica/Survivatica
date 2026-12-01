//! Smart removal: find the blocks of a schematic that nobody will ever see,
//! typically the terrain saved below a build, without touching anything
//! that can be seen or walked through (builds, paths, tunnels, lake beds).
//!
//! Every block type may go; what decides is where the block is:
//! 0. **Ground around**: outside the schematic counts as solid ground, so the
//!    faces of the terrain cut by the selection are not exposed. When the
//!    build was cut out of its terrain (an island with nothing around, down
//!    to the bottom of the schematic), the air around it below the ground
//!    level is virtual ground too: it fills from the empty columns through
//!    air, up to the ground level (given, or the median height of the build
//!    where it meets the void).
//! 1. **Open air**: air reachable from the sky. A column is open from the top
//!    of the schematic down to its first opaque full block, then open air
//!    spreads (6 neighbours) through everything that is not an opaque full
//!    block: air, water, glass, leaves, doors, slabs, plants... so tunnels,
//!    basements and rooms behind a door are reached. With `min_light`, only
//!    air lit like in Minecraft counts: sky light (15 under the sky, -1 per
//!    block sideways or under water and leaves) or light sources placed by
//!    the builder (torches, lanterns, glowstone...; lava, magma, glow lichen
//!    and other natural lights do not count). Natural caves are dark beyond
//!    their entrance and go; a lit tunnel or room stays, even sealed.
//!    Optionally, sealed air pockets of a minimum size count as open too.
//! 2. **Skin**: blocks within `skin` blocks of open air (cube distance, so
//!    diagonals count) are kept; every other block is removed.
//! 3. **Safety**: blocks above `y_max` and (optionally) blocks with a block
//!    entity are kept, and so is the column under a kept falling block
//!    (sand, gravel, concrete powder...) so that it keeps its support.

use std::sync::atomic::{AtomicBool, Ordering};

use glam::IVec3;
use litestudio_materials::BlockCatalog;
use litestudio_schematic::{BlockState, Structure};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    /// Thickness kept around open air: 1 keeps only the blocks touching it.
    pub skin: u8,
    /// Air pockets cut off from the sky count as open air from this many
    /// cells on (0: never).
    pub min_pocket: u32,
    /// Never remove blocks with a block entity (chests, signs, spawners...).
    pub keep_block_entities: bool,
    /// Never remove blocks above this Y.
    pub y_max: Option<i32>,
    /// Ground level around the build, for columns left empty.
    pub ground: Ground,
    /// Air counts as open only with this light level (1–15; 0: any air
    /// reachable from the sky).
    pub min_light: u8,
}

impl Default for Config {
    fn default() -> Self {
        Self { skin: 2, min_pocket: 0, keep_block_entities: true, y_max: None, ground: Ground::Auto, min_light: 1 }
    }
}

/// Ground level around the build: empty columns are solid up to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ground {
    /// Empty columns are empty (floating builds).
    None,
    /// Median height of the build's edge, where it meets empty columns.
    Auto,
    /// Solid up to this Y (included).
    At(i32),
}

/// Grids larger than this are refused. The analysis needs about four bytes
/// per cell (kind, flags, light level, skin mask), plus flood-fill stacks of
/// four bytes per pushed cell in the worst case.
pub const MAX_CELLS: u64 = 800_000_000;

#[derive(Debug, Clone, Default)]
pub struct Analysis {
    /// One flag per block of the structure (same indices as `positions`).
    pub remove: Vec<bool>,
    /// Number of `true` in `remove`.
    pub removed: usize,
    /// Cells of open air (sky + counted pockets).
    pub open_cells: u64,
    /// Sealed air pockets found / counted as open air (when `min_pocket > 0`).
    pub pockets: usize,
    pub pockets_kept: usize,
    /// Ground level used for empty columns.
    pub ground_y: Option<i32>,
    /// Air cells reachable from the sky but too dark to count (`min_light`).
    pub dark_cells: u64,
}

impl Analysis {
    /// The structure without the removed blocks.
    pub fn kept(&self, s: &Structure) -> Structure {
        let mut out = s.clone();
        out.retain_blocks(|i| !self.remove[i]);
        out
    }

    /// Only the removed blocks, to check what goes.
    pub fn removed_only(&self, s: &Structure) -> Structure {
        let mut out = s.clone();
        out.retain_blocks(|i| self.remove[i]);
        out
    }

    /// Removed blocks per palette index.
    pub fn removed_per_state(&self, s: &Structure) -> Vec<u64> {
        let mut counts = vec![0u64; s.palette.len()];
        for (&st, _) in s.states.iter().zip(&self.remove).filter(|(_, r)| **r) {
            counts[st as usize] += 1;
        }
        counts
    }
}

// Cell kinds (low bits) and flags.
const EMPTY: u8 = 0;
/// Lets air and sight through (non-full or see-through block, liquid).
const PASSABLE: u8 = 1;
/// Opaque full block.
const SOLID: u8 = 2;
const KIND: u8 = 3;
/// Falls without support.
const FALLS: u8 = 4;
/// Passable but dims light (water, leaves, ice...).
const DIMS: u8 = 8;

// Flags.
const OPEN: u8 = 1;
const SEEN: u8 = 2;
const KEEP: u8 = 4;
const REACH: u8 = 8;

/// Light sources that occur naturally underground: they do not make a cave a room.
const NATURAL_LIGHTS: &[&str] = &[
    "lava",
    "magma_block",
    "glow_lichen",
    "fire",
    "soul_fire",
    "amethyst_cluster",
    "cave_vines",
    "cave_vines_plant",
    "brown_mushroom",
    "sculk_sensor",
    "calibrated_sculk_sensor",
    "sculk_catalyst",
    "end_portal",
    "end_gateway",
    "nether_portal",
];

/// Light emitted by a block placed by the builder (0 for natural lights).
pub fn emitted_light(state: &BlockState, catalog: &BlockCatalog) -> u8 {
    let name = state.name();
    if !state.is_vanilla() || NATURAL_LIGHTS.contains(&name) || name.ends_with("amethyst_bud") {
        return 0;
    }
    if state.prop("lit") == Some("false") {
        return 0;
    }
    // Candles and sea pickles come by 1 to 4: clamp whatever the file says.
    let count = |key: &str| state.prop(key).and_then(|v| v.parse::<u8>().ok()).unwrap_or(1).clamp(1, 4);
    match name {
        "redstone_lamp"
        | "copper_bulb"
        | "exposed_copper_bulb"
        | "weathered_copper_bulb"
        | "oxidized_copper_bulb"
        | "waxed_copper_bulb"
        | "waxed_exposed_copper_bulb"
        | "waxed_weathered_copper_bulb"
        | "waxed_oxidized_copper_bulb" => {
            if state.prop("lit") == Some("true") {
                15
            } else {
                0
            }
        }
        "furnace" | "smoker" | "blast_furnace" => 13,
        "light" => state.prop("level").and_then(|v| v.parse::<u8>().ok()).unwrap_or(15).min(15),
        "sea_pickle" => {
            if state.prop("waterlogged") == Some("true") {
                3 * (count("pickles") + 1)
            } else {
                0
            }
        }
        n if n.ends_with("candle") => 3 * count("candles"),
        _ => catalog.get(state.id()).map_or(0, |d| d.traits.emit_light).min(15),
    }
}

/// Kind of a block state: `SOLID` or `PASSABLE`, plus `FALLS`.
pub fn kind_of(state: &BlockState, catalog: &BlockCatalog) -> u8 {
    let name = state.name();
    if matches!(name, "air" | "cave_air" | "void_air") && state.is_vanilla() {
        return EMPTY;
    }
    let def = catalog.get(state.id()).filter(|_| state.is_vanilla());
    let solid = match def {
        _ if name.ends_with("_slab") => state.prop("type") == Some("double"),
        Some(def) => def.traits.is_opaque_cube(),
        // Modded or unknown: assume a full block.
        None => true,
    };
    let dims = !solid && def.is_some_and(|d| d.traits.filter_light > 0);
    let falls = matches!(
        name,
        "sand"
            | "red_sand"
            | "suspicious_sand"
            | "gravel"
            | "suspicious_gravel"
            | "anvil"
            | "chipped_anvil"
            | "damaged_anvil"
            | "dragon_egg"
            | "scaffolding"
    ) || name.ends_with("_concrete_powder");
    (if solid { SOLID } else { PASSABLE }) | if falls { FALLS } else { 0 } | if dims { DIMS } else { 0 }
}

/// Dense grid over the schematic bounds.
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

    fn index(&self, p: IVec3) -> usize {
        let l = (p - self.min).as_uvec3();
        (l.y as usize * self.dz + l.z as usize) * self.dx + l.x as usize
    }

    fn xyz(&self, i: usize) -> (usize, usize, usize) {
        (i % self.dx, i / self.layer(), (i / self.dx) % self.dz)
    }

    /// The 6 face neighbours of `i` inside the grid.
    fn neighbours(&self, i: usize, mut f: impl FnMut(usize)) {
        let (x, y, z) = self.xyz(i);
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
}

fn check(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) { Err("analyse annulée".into()) } else { Ok(()) }
}

/// Find the blocks of `s` that can go (see the crate docs). Out-of-range
/// settings are clamped: `skin` to at least 1, `min_light` to at most 15.
pub fn analyse(s: &Structure, cfg: &Config, cancel: &AtomicBool) -> Result<Analysis, String> {
    let cfg = Config { skin: cfg.skin.max(1), min_light: cfg.min_light.min(15), ..*cfg };
    let bounds = match (s.bounds(), s.content_bounds()) {
        (Some(a), Some(b)) => a.union(&b),
        (_, Some(b)) => b,
        _ => return Ok(Analysis::default()),
    };
    // Sizes in i64: corners far apart could overflow i32.
    let size = bounds.max.as_i64vec3() - bounds.min.as_i64vec3();
    let too_big = || format!("schematic trop grande pour l'analyse ({} × {} × {} blocs)", size.x, size.y, size.z);
    if size.min_element() <= 0 {
        return Ok(Analysis { remove: vec![false; s.positions.len()], ..Analysis::default() });
    }
    // One more empty layer on top: above the schematic is open sky, even
    // where its top layer is opaque (cropped terrain, a flat roof).
    let volume = |dy: u64| (size.x as u64).checked_mul(dy).and_then(|c| c.checked_mul(size.z as u64));
    if volume(size.y as u64).is_none_or(|v| v > MAX_CELLS)
        || volume(size.y as u64 + 1).is_none_or(|v| v > u64::from(u32::MAX))
    {
        return Err(too_big());
    }
    let g = Grid { min: bounds.min, dx: size.x as usize, dy: size.y as usize + 1, dz: size.z as usize };
    let n = g.len();
    // Cells of the schematic itself, without the sky layer.
    let n_real = n - g.layer();
    let catalog = BlockCatalog::embedded();
    let kinds: Vec<u8> = s.palette.iter().map(|b| kind_of(b, catalog)).collect();
    let mut cell = vec![EMPTY; n];
    for (&p, &st) in s.positions.iter().zip(&s.states) {
        cell[g.index(p)] = kinds[st as usize];
    }
    let solid = |c: u8| c & KIND == SOLID;
    check(cancel)?;

    // 0. Virtual ground in the columns left empty around the build.
    let ground_y = match cfg.ground {
        Ground::None => None,
        Ground::Auto => auto_ground(&g, &cell).map(|y| y + bounds.min.y),
        Ground::At(y) => Some(y),
    };
    if let Some(gy) = ground_y
        && gy >= bounds.min.y
    {
        // Never into the sky layer.
        let top = (i64::from(gy) - i64::from(bounds.min.y)).min(g.dy as i64 - 2) as usize;
        fill_ground(&g, &mut cell, top);
    }
    check(cancel)?;

    // 1. Open air: columns open to the sky, then everything they lead to.
    let mut flags = vec![0u8; n];
    for z in 0..g.dz {
        for x in 0..g.dx {
            for y in (0..g.dy).rev() {
                let i = (y * g.dz + z) * g.dx + x;
                if solid(cell[i]) {
                    break;
                }
                flags[i] |= REACH;
            }
        }
    }
    // Stacks of u32 (the grid has fewer than 2^32 cells): half the memory.
    let mut stack: Vec<u32> = Vec::new();
    let spread = |stack: &mut Vec<u32>, flags: &mut [u8]| {
        while let Some(i) = stack.pop() {
            g.neighbours(i as usize, |j| {
                if flags[j] & REACH == 0 && !solid(cell[j]) {
                    flags[j] |= REACH;
                    stack.push(j as u32);
                }
            });
        }
    };
    for i in 0..n {
        if flags[i] & REACH != 0 {
            // Above is open or outside, below is solid or outside: only the
            // sides can lead somewhere new.
            let (x, _, z) = g.xyz(i);
            let side = [
                (x > 0).then(|| i - 1),
                (x + 1 < g.dx).then(|| i + 1),
                (z > 0).then(|| i - g.dx),
                (z + 1 < g.dz).then(|| i + g.dx),
            ];
            for j in side.into_iter().flatten() {
                if flags[j] & REACH == 0 && !solid(cell[j]) {
                    flags[j] |= REACH;
                    stack.push(j as u32);
                }
            }
            spread(&mut stack, &mut flags);
        }
    }
    check(cancel)?;

    // Open air: reached, or lit when light counts.
    let mut dark_cells = 0;
    if cfg.min_light == 0 {
        for f in &mut flags {
            if *f & REACH != 0 {
                *f |= OPEN;
            }
        }
    } else {
        let emitters: Vec<u8> = s.palette.iter().map(|b| emitted_light(b, catalog)).collect();
        let sources = s
            .positions
            .iter()
            .zip(&s.states)
            .filter(|(_, st)| emitters[**st as usize] > 0)
            .map(|(&p, &st)| (g.index(p), emitters[st as usize]));
        let light = light_levels(&g, &cell, sources);
        for ((f, &l), &c) in flags.iter_mut().zip(&light).zip(&cell) {
            if !solid(c) && l >= cfg.min_light {
                *f |= OPEN;
            } else if *f & REACH != 0 {
                dark_cells += 1;
            }
        }
        check(cancel)?;
    }

    // 2. Sealed pockets big enough to be rooms.
    let (mut pockets, mut pockets_kept) = (0, 0);
    if cfg.min_pocket > 0 {
        let mut component = Vec::new();
        for i in 0..n {
            if flags[i] & (OPEN | REACH | SEEN) != 0 || solid(cell[i]) {
                continue;
            }
            component.clear();
            flags[i] |= SEEN;
            stack.push(i as u32);
            while let Some(c) = stack.pop() {
                component.push(c);
                g.neighbours(c as usize, |j| {
                    if flags[j] & (OPEN | REACH | SEEN) == 0 && !solid(cell[j]) {
                        flags[j] |= SEEN;
                        stack.push(j as u32);
                    }
                });
            }
            pockets += 1;
            if component.len() >= cfg.min_pocket as usize {
                pockets_kept += 1;
                for &c in &component {
                    flags[c as usize] |= OPEN;
                }
            }
        }
        check(cancel)?;
    }
    let open_cells = flags[..n_real].iter().filter(|&&f| f & OPEN != 0).count() as u64;

    // 3. Skin: dilate open air by a cube of radius `skin`, one axis at a time.
    let mut near: Vec<bool> = flags.iter().map(|&f| f & OPEN != 0).collect();
    let r = usize::from(cfg.skin);
    dilate(&mut near, g.dx, 1, g.dz * g.dy, |line| line * g.dx, r);
    dilate(&mut near, g.dz, g.dx, g.dx * g.dy, |line| (line / g.dx) * g.layer() + line % g.dx, r);
    dilate(&mut near, g.dy, g.layer(), g.layer(), |line| line, r);
    for (f, &k) in flags.iter_mut().zip(&near) {
        if k {
            *f |= KEEP;
        }
    }
    drop(near);
    check(cancel)?;

    // 4. Safety rules.
    if let Some(y_max) = cfg.y_max {
        let from = (i64::from(y_max) + 1 - i64::from(bounds.min.y)).clamp(0, g.dy as i64) as usize;
        for f in &mut flags[from * g.layer()..] {
            *f |= KEEP;
        }
    }
    if cfg.keep_block_entities {
        for t in &s.tile_entities {
            if bounds.contains(t.pos) {
                flags[g.index(t.pos)] |= KEEP;
            }
        }
    }
    // Falling blocks keep what holds them up (top-down, so chains of sand work).
    for i in (0..n).rev() {
        if cell[i] & FALLS == 0 || flags[i] & KEEP == 0 {
            continue;
        }
        let mut j = i;
        while j >= g.layer() {
            j -= g.layer();
            if cell[j] == EMPTY {
                break;
            }
            flags[j] |= KEEP;
            if cell[j] & FALLS == 0 {
                break;
            }
        }
    }

    let remove: Vec<bool> = s.positions.iter().map(|&p| flags[g.index(p)] & KEEP == 0).collect();
    let removed = remove.iter().filter(|&&r| r).count();
    Ok(Analysis { remove, removed, open_cells, pockets, pockets_kept, ground_y, dark_cells })
}

/// Median height (grid y) of the build's edge: the top opaque block of the
/// columns that have blocks and touch a column without any. Where the build
/// meets the void is where the ground (or the sea) was.
fn auto_ground(g: &Grid, cell: &[u8]) -> Option<i32> {
    let layer = g.layer();
    // Highest y with a block (any kind), and highest opaque block, per column.
    let mut top: Vec<Option<usize>> = vec![None; layer];
    let mut top_solid: Vec<Option<usize>> = vec![None; layer];
    for y in 0..g.dy {
        for c in 0..layer {
            let k = cell[y * layer + c];
            if k != EMPTY {
                top[c] = Some(y);
                if k & KIND == SOLID {
                    top_solid[c] = Some(y);
                }
            }
        }
    }
    let mut edge = Vec::new();
    for z in 0..g.dz {
        for x in 0..g.dx {
            let c = z * g.dx + x;
            let Some(h) = top_solid[c] else { continue };
            let empty = |c: usize| top[c].is_none();
            let next_to_empty = (x > 0 && empty(c - 1))
                || (x + 1 < g.dx && empty(c + 1))
                || (z > 0 && empty(c - g.dx))
                || (z + 1 < g.dz && empty(c + g.dx));
            if next_to_empty {
                edge.push(h as i32);
            }
        }
    }
    if edge.is_empty() {
        return None;
    }
    let mid = edge.len() / 2;
    Some(*edge.select_nth_unstable(mid).1)
}

/// Turn the air around the build below `top` (grid y, included) into solid
/// ground: flood from the columns without any block up to `top`, through
/// air. In columns with blocks, only covered air (an opaque block somewhere
/// above: under an island, an overhang) is filled, so the surface of the
/// build is never buried, even under trees.
fn fill_ground(g: &Grid, cell: &mut [u8], top: usize) {
    let layer = g.layer();
    let mut stack: Vec<u32> = Vec::new();
    for c in 0..layer {
        if (0..=top).all(|y| cell[y * layer + c] == EMPTY) {
            for y in 0..=top {
                cell[y * layer + c] = SOLID;
                stack.push((y * layer + c) as u32);
            }
        }
    }
    // Highest opaque block of every column, to know what is covered.
    let mut highest = vec![None; layer];
    for y in 0..g.dy {
        for (c, h) in highest.iter_mut().enumerate() {
            if cell[y * layer + c] & KIND == SOLID {
                *h = Some(y);
            }
        }
    }
    while let Some(i) = stack.pop() {
        g.neighbours(i as usize, |j| {
            let (y, c) = (j / layer, j % layer);
            if cell[j] == EMPTY && y <= top && highest[c].is_some_and(|h| h > y) {
                cell[j] = SOLID;
                stack.push(j as u32);
            }
        });
    }
}

/// Light level of every cell, like Minecraft: sky light 15 down open columns
/// (-1 per dimming block), block light from `sources`, -1 per block sideways
/// (-2 through dimming blocks); opaque full blocks stop it.
fn light_levels(g: &Grid, cell: &[u8], sources: impl Iterator<Item = (usize, u8)>) -> Vec<u8> {
    let solid = |c: u8| c & KIND == SOLID;
    let dims = |c: u8| u8::from(c & DIMS != 0);
    let n = g.len();
    let mut light = vec![0u8; n];
    for z in 0..g.dz {
        for x in 0..g.dx {
            let mut l = 15u8;
            for y in (0..g.dy).rev() {
                let i = (y * g.dz + z) * g.dx + x;
                if solid(cell[i]) {
                    break;
                }
                l = l.saturating_sub(dims(cell[i]));
                if l == 0 {
                    break;
                }
                light[i] = l;
            }
        }
    }
    let mut buckets: Vec<Vec<u32>> = vec![Vec::new(); 16];
    // Only sky cells that can light a darker neighbour need to spread.
    for i in 0..n {
        let l = light[i];
        if l < 2 {
            continue;
        }
        let mut darker = false;
        g.neighbours(i, |j| darker |= !solid(cell[j]) && light[j] + 1 < l);
        if darker {
            buckets[usize::from(l)].push(i as u32);
        }
    }
    for (i, e) in sources {
        let e = e.min(15);
        if e > light[i] {
            light[i] = e;
            buckets[usize::from(e)].push(i as u32);
        }
    }
    for level in (2..=15u8).rev() {
        let bucket = std::mem::take(&mut buckets[usize::from(level)]);
        for &i in &bucket {
            let i = i as usize;
            if light[i] != level {
                continue;
            }
            g.neighbours(i, |j| {
                if solid(cell[j]) {
                    return;
                }
                let l = level.saturating_sub(1 + dims(cell[j]));
                if l > light[j] {
                    light[j] = l;
                    buckets[usize::from(l)].push(j as u32);
                }
            });
        }
    }
    light
}

/// Dilate `mask` by `r` along one axis: `count` lines of `len` cells, cell
/// `k` of line `l` at `start(l) + k * stride`.
fn dilate(mask: &mut [bool], len: usize, stride: usize, count: usize, start: impl Fn(usize) -> usize, r: usize) {
    if r == 0 || len == 0 {
        return;
    }
    let mut line = vec![false; len];
    for l in 0..count {
        let s = start(l);
        for (k, v) in line.iter_mut().enumerate() {
            *v = mask[s + k * stride];
        }
        // Distance to the last set cell before (forward) and after (backward).
        let mut last: Option<usize> = None;
        for k in 0..len {
            if line[k] {
                last = Some(k);
            } else if last.is_some_and(|p| k - p <= r) {
                mask[s + k * stride] = true;
            }
        }
        last = None;
        for k in (0..len).rev() {
            if line[k] {
                last = Some(k);
            } else if last.is_some_and(|p| p - k <= r) {
                mask[s + k * stride] = true;
            }
        }
    }
}

#[cfg(test)]
mod tests;
