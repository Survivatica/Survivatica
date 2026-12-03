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
