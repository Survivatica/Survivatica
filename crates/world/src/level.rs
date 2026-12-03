//! A world folder: its `level.dat`, its dimensions, and where the saves of
//! the usual launchers are.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use glam::DVec3;
use litestudio_nbt::{Compound, Tag};

use crate::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Dimension {
    #[default]
    Overworld,
    Nether,
    End,
}

impl Dimension {
    pub const ALL: [Dimension; 3] = [Dimension::Overworld, Dimension::Nether, Dimension::End];

    pub fn label(self) -> &'static str {
        match self {
            Dimension::Overworld => "Overworld",
            Dimension::Nether => "Nether",
            Dimension::End => "End",
        }
    }

    /// `overworld`, `the_nether`, `the_end` (vanilla ids without namespace).
    pub fn id(self) -> &'static str {
        self.modern_dir()
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|d| id.ends_with(d.modern_dir()))
    }

    /// Folder under `dimensions/minecraft/` (26.1+).
    fn modern_dir(self) -> &'static str {
        match self {
            Dimension::Overworld => "overworld",
            Dimension::Nether => "the_nether",
            Dimension::End => "the_end",
        }
    }

    /// Folder before 26.1 (the overworld is the world folder itself).
    fn legacy_dir(self) -> Option<&'static str> {
        match self {
            Dimension::Overworld => None,
            Dimension::Nether => Some("DIM-1"),
            Dimension::End => Some("DIM1"),
        }
    }

    /// From a player's `Dimension` tag (string id, or number before 1.16).
    fn from_tag(tag: &Tag) -> Option<Self> {
        match tag {
            Tag::String(s) => match s.as_str() {
                "minecraft:overworld" | "overworld" => Some(Self::Overworld),
                "minecraft:the_nether" | "the_nether" => Some(Self::Nether),
                "minecraft:the_end" | "the_end" => Some(Self::End),
                _ => None,
            },
            t => match t.as_i64()? {
                0 => Some(Self::Overworld),
                -1 => Some(Self::Nether),
                1 => Some(Self::End),
                _ => None,
            },
        }
    }
}

/// Where the player was at the last save.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerPos {
    pub pos: DVec3,
    pub dimension: Dimension,
}

#[derive(Debug, Clone)]
pub struct World {
    pub root: PathBuf,
    pub name: String,
    pub data_version: Option<i32>,
    /// Game version that last saved it ("1.21.11"), when recorded.
    pub version_name: Option<String>,
    pub player: Option<PlayerPos>,
    /// When the world was last saved by the game (`LastPlayed`, ms since the epoch).
    pub last_played: Option<i64>,
}

/// A folder is a world when it has a `level.dat`.
pub fn is_world_dir(path: &Path) -> bool {
    path.join("level.dat").is_file()
}

/// Read a (gzip) NBT file, again a little later if it is being replaced.
fn read_nbt(path: &Path) -> Result<Compound> {
    let mut last = None;
    for attempt in 0..4 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(60));
        }
        match std::fs::read(path) {
            Ok(bytes) => match litestudio_nbt::from_bytes(&bytes) {
                Ok((_, root)) => return Ok(root),
                Err(e) => last = Some(Error::from(e)),
            },
            // The game replaces level.dat by renaming files: it may be missing for an instant.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && attempt < 3 => last = Some(e.into()),
            Err(e) => return Err(e.into()),
        }
    }
    Err(last.unwrap_or_else(|| Error::Format("unreadable file".into())))
}

fn player_from(c: &Compound) -> Option<PlayerPos> {
    let Some(Tag::List(pos)) = c.get("Pos") else { return None };
    let v: Vec<f64> = pos.items.iter().filter_map(Tag::as_f64).collect();
    let [x, y, z] = v[..] else { return None };
    let dimension = c.get("Dimension").and_then(Dimension::from_tag).unwrap_or_default();
    Some(PlayerPos { pos: DVec3::new(x, y, z), dimension })
}

fn newest_file(dir: &Path, ext: &str) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == ext))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .max_by_key(|(t, _)| *t)
        .map(|(_, p)| p)
}

impl World {
    pub fn open(root: &Path) -> Result<Self> {
        let level = root.join("level.dat");
        if !level.is_file() {
            return Err(Error::Format("not a Minecraft world (no level.dat)".into()));
        }
        let root_nbt = read_nbt(&level)?;
        let data = match root_nbt.get("Data") {
            Some(Tag::Compound(d)) => d,
            _ => return Err(Error::Format("level.dat without Data".into())),
        };
        let folder = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let name = data.get("LevelName").and_then(Tag::as_str).filter(|s| !s.is_empty()).map_or(folder, str::to_owned);
        let data_version = data.get("DataVersion").and_then(Tag::as_i64).map(|v| v as i32);
        let version_name = match data.get("Version") {
            Some(Tag::Compound(v)) => v.get("Name").and_then(Tag::as_str).map(str::to_owned),
            _ => None,
        };
        let mut player = match data.get("Player") {
            Some(Tag::Compound(p)) => player_from(p),
            _ => None,
        };
        if player.is_none() {
            // Newer versions keep the player in its own file.
            for dir in ["players/data", "playerdata"] {
                if let Some(file) = newest_file(&root.join(dir), "dat")
                    && let Ok(p) = read_nbt(&file)
                {
                    player = player_from(&p);
                    break;
                }
            }
        }
        let last_played = data.get("LastPlayed").and_then(Tag::as_i64);
        Ok(Self { root: root.to_owned(), name, data_version, version_name, player, last_played })
    }

    /// Folder of the region files of `dim`, if it has any.
    pub fn region_dir(&self, dim: Dimension) -> Option<PathBuf> {
        let modern = self.root.join("dimensions/minecraft").join(dim.modern_dir()).join("region");
        let legacy = match dim.legacy_dir() {
            Some(d) => self.root.join(d).join("region"),
            None => self.root.join("region"),
        };
        [modern, legacy].into_iter().find(|p| p.is_dir())
    }

    /// Dimensions with saved chunks.
    pub fn dimensions(&self) -> Vec<Dimension> {
        Dimension::ALL.into_iter().filter(|&d| self.region_dir(d).is_some()).collect()
    }

    /// The `.minecraft` (or instance) folder holding this world, when it is
    /// in a `saves` folder.
    pub fn game_dir(&self) -> Option<PathBuf> {
        let saves = self.root.parent()?;
        (saves.file_name()? == "saves").then(|| saves.parent().map(Path::to_owned)).flatten()
    }
}

/// A world found in a launcher's `saves` folder.
#[derive(Debug, Clone)]
pub struct SaveEntry {
    pub path: PathBuf,
    /// Folder name (the display name needs `level.dat`).
    pub folder: String,
    /// "Minecraft Launcher", "Prism Launcher: <instance>"...
    pub source: String,
    pub modified: Option<SystemTime>,
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from)
}

/// `saves` folders of the usual launchers, with a description.
fn saves_dirs() -> Vec<(PathBuf, String)> {
    let mut dirs: Vec<(PathBuf, String)> = Vec::new();
    let mut instance_roots: Vec<(PathBuf, &str)> = Vec::new();
    let launcher = "Minecraft Launcher".to_owned();
    if let Some(h) = home() {
        dirs.push((h.join(".minecraft/saves"), launcher.clone()));
        dirs.push((h.join(".var/app/com.mojang.Minecraft/.minecraft/saves"), launcher.clone()));
        dirs.push((h.join("Library/Application Support/minecraft/saves"), launcher.clone()));
        instance_roots.push((h.join(".local/share/PrismLauncher/instances"), "Prism Launcher"));
        instance_roots
            .push((h.join(".var/app/org.prismlauncher.PrismLauncher/data/PrismLauncher/instances"), "Prism Launcher"));
        instance_roots.push((h.join("Library/Application Support/PrismLauncher/instances"), "Prism Launcher"));
        instance_roots.push((h.join(".local/share/multimc/instances"), "MultiMC"));
        instance_roots.push((h.join("curseforge/minecraft/Instances"), "CurseForge"));
        instance_roots.push((h.join(".local/share/ModrinthApp/profiles"), "Modrinth App"));
        instance_roots.push((h.join("Library/Application Support/ModrinthApp/profiles"), "Modrinth App"));
    }
    if let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from) {
        dirs.push((appdata.join(".minecraft/saves"), launcher));
        instance_roots.push((appdata.join("PrismLauncher/instances"), "Prism Launcher"));
        instance_roots.push((appdata.join("ModrinthApp/profiles"), "Modrinth App"));
    }
    for (root, name) in instance_roots {
        let Ok(entries) = std::fs::read_dir(&root) else { continue };
        for e in entries.flatten() {
            let instance = e.file_name().to_string_lossy().into_owned();
            for sub in [".minecraft/saves", "minecraft/saves", "saves"] {
                let p = e.path().join(sub);
                if p.is_dir() {
                    dirs.push((p, format!("{name}: {instance}")));
                    break;
                }
            }
        }
    }
    dirs
}

/// Game folders (`.minecraft` or instances) of the usual launchers.
pub fn game_dirs() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for (saves, _) in saves_dirs() {
        if let Some(game) = saves.parent().filter(|g| g.is_dir())
            && !out.iter().any(|o| o == game)
        {
            out.push(game.to_owned());
        }
    }
    out
}

/// The player's total play time in ticks, from the world's `stats` files
/// (the largest one: the singleplayer player, or the most active).
pub fn play_ticks(root: &Path) -> Option<i64> {
    let entries = std::fs::read_dir(root.join("stats")).ok()?;
    entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter(|e| e.metadata().is_ok_and(|m| m.len() < 16 << 20))
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .filter_map(|text| play_ticks_of(&text))
        .max()
}

/// `stats.minecraft:custom.minecraft:play_time` (`play_one_minute` before 1.17).
fn play_ticks_of(json: &str) -> Option<i64> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let custom = v.get("stats")?.get("minecraft:custom")?;
    ["minecraft:play_time", "minecraft:play_one_minute"].iter().find_map(|k| custom.get(*k)?.as_i64())
}

/// Worlds of the usual launchers, most recently played first.
pub fn find_saves() -> Vec<SaveEntry> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (dir, source) in saves_dirs() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            let path = e.path();
            if !is_world_dir(&path) || !seen.insert(path.canonicalize().unwrap_or_else(|_| path.clone())) {
                continue;
            }
            let modified = std::fs::metadata(path.join("level.dat")).and_then(|m| m.modified()).ok();
            out.push(SaveEntry {
                folder: e.file_name().to_string_lossy().into_owned(),
                path,
                source: source.clone(),
                modified,
            });
        }
    }
    out.sort_by_key(|s| std::cmp::Reverse(s.modified));
    out
}

#[cfg(test)]
mod stat_tests {
    use super::*;

    #[test]
    fn play_time_from_stats() {
        let json =
            r#"{"stats":{"minecraft:custom":{"minecraft:play_time":72000,"minecraft:jump":3}},"DataVersion":3953}"#;
        assert_eq!(play_ticks_of(json), Some(72000));
        assert_eq!(play_ticks_of(r#"{"stats":{"minecraft:custom":{"minecraft:play_one_minute":5}}}"#), Some(5));
        assert_eq!(play_ticks_of("{}"), None);
        assert_eq!(Dimension::from_id("minecraft:the_nether"), Some(Dimension::Nether));
        assert_eq!(Dimension::from_id("overworld"), Some(Dimension::Overworld));
    }
}
