//! Schematic placements saved by the Litematica mod, to find where a build
//! stands in the world without typing coordinates.
//!
//! Litematica keeps them in `<game dir>/config/litematica/litematica_*.json`
//! (one file per world or server): `placements.placements[]`, each with the
//! absolute `schematic` path, `origin` `[x, y, z]`, `rotation` and `mirror`.
//! Read-only, like everything here.

use std::path::{Path, PathBuf};

use glam::IVec3;
use serde_json::Value;

/// Larger files are not Litematica's (they hold a few placements).
const MAX_FILE: u64 = 32 << 20;

#[derive(Debug, Clone, PartialEq)]
pub struct Placement {
    pub name: String,
    pub schematic: PathBuf,
    /// Where the schematic's origin (0, 0, 0) is in the world.
    pub origin: IVec3,
    /// `NONE`, `CLOCKWISE_90`, `CLOCKWISE_180`, `COUNTERCLOCKWISE_90`.
    pub rotation: String,
    /// `NONE`, `LEFT_RIGHT` (flip along Z), `FRONT_BACK` (flip along X).
    pub mirror: String,
    pub enabled: bool,
    /// The file it was found in (tells the world or server).
    pub source: PathBuf,
}

impl Placement {
    /// Clockwise quarter turns.
    pub fn quarter_turns(&self) -> u8 {
        match self.rotation.as_str() {
            "CLOCKWISE_90" => 1,
            "CLOCKWISE_180" => 2,
            "COUNTERCLOCKWISE_90" => 3,
            _ => 0,
        }
    }
}

fn parse_placement(v: &Value, source: &Path) -> Option<Placement> {
    let schematic = PathBuf::from(v.get("schematic")?.as_str()?);
    let o = v.get("origin")?.as_array()?;
    let coord = |i: usize| o.get(i)?.as_i64().map(|c| c as i32);
    let origin = IVec3::new(coord(0)?, coord(1)?, coord(2)?);
    let text = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("NONE").to_owned();
    Some(Placement {
        name: v.get("name").and_then(Value::as_str).unwrap_or_default().to_owned(),
        schematic,
        origin,
        rotation: text("rotation"),
        mirror: text("mirror"),
        enabled: v.get("enabled").and_then(Value::as_bool).unwrap_or(true),
        source: source.to_owned(),
    })
}

/// Placements of one Litematica data file.
pub fn parse_file(json: &str, source: &Path) -> Vec<Placement> {
    let Ok(root) = serde_json::from_str::<Value>(json) else { return Vec::new() };
    let list = match root.get("placements") {
        Some(Value::Object(m)) => m.get("placements").and_then(Value::as_array),
        Some(Value::Array(a)) => Some(a),
        _ => None,
    };
    list.into_iter().flatten().filter_map(|p| parse_placement(p, source)).collect()
}

/// Every placement saved under `game_dir` (a `.minecraft` or instance folder).
pub fn find_placements(game_dir: &Path) -> Vec<Placement> {
    let dir = game_dir.join("config/litematica");
    let Ok(entries) = std::fs::read_dir(&dir) else { return Vec::new() };
    let mut out = Vec::new();
    for e in entries.flatten() {
        let path = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if !(name.starts_with("litematica_") && name.ends_with(".json")) {
            continue;
        }
        if e.metadata().map_or(true, |m| m.len() > MAX_FILE) {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(&path) {
            out.extend(parse_file(&text, &path));
        }
    }
    out
}

/// The world (save folder) and dimension a placement belongs to, from the
/// name of the Litematica file it was found in:
/// `litematica_<world>_dim_<namespace>_<dimension>.json`, where `<world>` is
/// the world's name (`LevelName`, made safe for a file name), not its folder.
/// Only singleplayer worlds of the same game folder are found: a server's
/// files are not on this computer.
pub fn world_of(p: &Placement) -> Option<(PathBuf, crate::Dimension)> {
    let stem = p.source.file_stem()?.to_str()?.strip_prefix("litematica_")?;
    let (world, dim) = match stem.rsplit_once("_dim_") {
        Some((w, d)) => (w, crate::Dimension::from_id(d)?),
        None => (stem, crate::Dimension::Overworld),
    };
    let saves = p.source.parent()?.parent()?.parent()?.join("saves");
    let worlds: Vec<PathBuf> =
        std::fs::read_dir(&saves).ok()?.flatten().map(|e| e.path()).filter(|p| crate::is_world_dir(p)).collect();
    // The world with that name, else the folder with that name.
    let named = worlds
        .iter()
        .find(|w| crate::World::open(w).is_ok_and(|level| safe_file_name(&level.name) == world))
        .or_else(|| worlds.iter().find(|w| w.file_name().is_some_and(|f| f == world)));
    named.map(|w| (w.clone(), dim))
}

/// A world name as Litematica puts it in a file name (malilib's
/// `generateSafeFileName`).
fn safe_file_name(name: &str) -> String {
    let kept: String = name
        .chars()
        .filter(|c| {
            !matches!(
                c,
                '/' | '\n' | '\r' | '\t' | '\0' | '\x0c' | '`' | '?' | '*' | '\\' | '<' | '>' | '|' | '"' | ':'
            )
        })
        .collect();
    kept.replace("COM", "").replace("PRN", "")
}

/// Placements of the schematic at `schematic` (same file, or same file name
/// when the path differs, e.g. a copy).
pub fn placements_of(game_dir: &Path, schematic: &Path) -> Vec<Placement> {
    let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_owned());
    let target = canon(schematic);
    let mut all = find_placements(game_dir);
    all.retain(|p| canon(&p.schematic) == target || p.schematic.file_name() == schematic.file_name());
    // Exact path first.
    all.sort_by_key(|p| canon(&p.schematic) != target);
    all
}

#[cfg(test)]
mod world_tests {
    use super::*;

    #[test]
    fn placement_files_name_their_world() {
        use litestudio_nbt::{Compound, Compression, Tag};
        let game = std::env::temp_dir().join(format!("survivatica-game-{}", std::process::id()));
        // Folder `castle_1`, named "Castle: west" in game; another one named as its folder.
        let world = |folder: &str, name: &str| {
            let root = game.join("saves").join(folder);
            std::fs::create_dir_all(&root).unwrap();
            let mut data = Compound::new();
            data.insert("LevelName".into(), Tag::String(name.into()));
            let mut level = Compound::new();
            level.insert("Data".into(), Tag::Compound(data));
            litestudio_nbt::write_file(root.join("level.dat"), &level, Compression::Gzip).unwrap();
            root
        };
        let castle = world("castle_1", "Castle: west");
        let plain = world("My World", "My World");
        let placement = |file: &str| Placement {
            name: "p".into(),
            schematic: "s.litematic".into(),
            origin: IVec3::ZERO,
            rotation: "NONE".into(),
            mirror: "NONE".into(),
            enabled: true,
            source: game.join("config/litematica").join(file),
        };
        assert_eq!(
            world_of(&placement("litematica_Castle west_dim_minecraft_the_nether.json")),
            Some((castle, crate::Dimension::Nether))
        );
        assert_eq!(
            world_of(&placement("litematica_My World_dim_minecraft_overworld.json")),
            Some((plain, crate::Dimension::Overworld))
        );
        assert_eq!(world_of(&placement("litematica_play.example.com_25565_dim_minecraft_overworld.json")), None);
        assert_eq!(world_of(&placement("litematica_My World_dim_mymod_moon.json")), None);
        let _ = std::fs::remove_dir_all(&game);
    }
}
