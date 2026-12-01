//! Layered resource sources: client jars, resource pack zips and directories.

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use zip::ZipArchive;

use crate::{AssetError, Result};

/// Files larger than this are treated as missing (no texture, model or
/// blockstate comes near; a hostile zip could claim gigabytes).
pub const MAX_ENTRY: u64 = 64 << 20;
/// Initial buffer for a read, whatever size the source declares.
const MAX_PREALLOC: u64 = 16 << 20;

/// Read at most `MAX_ENTRY` bytes from `r`; None (logged) if there are more.
fn read_capped(r: impl Read, declared: u64, path: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(declared.min(MAX_PREALLOC) as usize);
    r.take(MAX_ENTRY + 1).read_to_end(&mut out).ok()?;
    if out.len() as u64 > MAX_ENTRY {
        log::warn!("{path} is larger than {} MiB, ignored", MAX_ENTRY >> 20);
        return None;
    }
    Some(out)
}

enum Source {
    Zip { path: PathBuf, archive: Mutex<ZipArchive<Cursor<Vec<u8>>>> },
    Dir(PathBuf),
}

/// Where an indexed file lives.
#[derive(Clone, Copy)]
struct Entry {
    source: u16,
    /// Zip entry index (unused for directories).
    index: u32,
}

/// A stack of resource sources. Files are indexed once at open time (paths
/// below `assets/`, e.g. `minecraft/textures/block/stone.png`) and read lazily;
/// later sources override earlier ones.
pub struct ResourcePacks {
    sources: Vec<Source>,
    index: HashMap<String, Entry>,
}

impl std::fmt::Debug for ResourcePacks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResourcePacks")
            .field("sources", &self.source_paths())
            .field("files", &self.index.len())
            .finish()
    }
}

impl ResourcePacks {
    /// Open sources in priority order: later ones override earlier ones, so pass
    /// `[client.jar, resource_pack.zip]`.
    pub fn open(sources: &[PathBuf]) -> Result<Self> {
        let mut packs = Self { sources: Vec::new(), index: HashMap::new() };
        for path in sources {
            packs.add(path)?;
        }
        Ok(packs)
    }

    fn add(&mut self, path: &Path) -> Result<()> {
        let source = self.sources.len() as u16;
        if path.is_dir() {
            let root = if path.join("assets").is_dir() { path.join("assets") } else { path.to_owned() };
            let mut stack = vec![root.clone()];
            while let Some(dir) = stack.pop() {
                let entries = match std::fs::read_dir(&dir) {
                    Ok(entries) => entries,
                    Err(e) if dir == root => return Err(AssetError::io(&dir, e)),
                    Err(e) => {
                        log::warn!("skipping unreadable folder {}: {e}", dir.display());
                        continue;
                    }
                };
                for entry in entries.flatten() {
                    let p = entry.path();
                    // `DirEntry::file_type` does not follow symlinks: never
                    // descend into a linked folder (loops, escaping the pack),
                    // but a linked file is read like any other.
                    let Ok(ft) = entry.file_type() else { continue };
                    let is_file = ft.is_file() || (ft.is_symlink() && p.metadata().is_ok_and(|m| m.is_file()));
                    if ft.is_dir() {
                        stack.push(p);
                    } else if is_file && let Ok(rel) = p.strip_prefix(&root) {
                        let key = rel.to_string_lossy().replace('\\', "/");
                        self.index.insert(key, Entry { source, index: 0 });
                    }
                }
            }
            self.sources.push(Source::Dir(root));
            return Ok(());
        }
        let bytes = std::fs::read(path).map_err(|e| AssetError::io(path, e))?;
        let archive = ZipArchive::new(Cursor::new(bytes))
            .map_err(|e| AssetError::Archive { path: path.to_owned(), message: e.to_string() })?;
        let mut found = false;
        for (i, name) in archive.file_names_raw().enumerate() {
            let Ok(name) = std::str::from_utf8(name) else { continue };
            if let Some(rel) = name.strip_prefix("assets/")
                && !rel.is_empty()
                && !rel.ends_with('/')
            {
                found = true;
                self.index.insert(rel.to_owned(), Entry { source, index: i as u32 });
            }
        }
        if !found {
            return Err(AssetError::NotASource(path.to_owned()));
        }
        self.sources.push(Source::Zip { path: path.to_owned(), archive: Mutex::new(archive) });
        Ok(())
    }

    pub fn source_paths(&self) -> Vec<PathBuf> {
        self.sources
            .iter()
            .map(|s| match s {
                Source::Zip { path, .. } => path.clone(),
                Source::Dir(p) => p.clone(),
            })
            .collect()
    }

    /// Number of indexed files.
    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    pub fn contains(&self, path: &str) -> bool {
        self.index.contains_key(path)
    }

    /// Indexed paths starting with `prefix`.
    pub fn list<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.index.keys().filter(move |k| k.starts_with(prefix)).map(String::as_str)
    }

    /// Raw bytes of a file below `assets/` (e.g. `minecraft/blockstates/stone.json`).
    /// Files over `MAX_ENTRY` bytes are treated as missing.
    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        let entry = *self.index.get(path)?;
        match &self.sources[entry.source as usize] {
            Source::Dir(root) => {
                let file = std::fs::File::open(root.join(path)).ok()?;
                let declared = file.metadata().map_or(0, |m| m.len());
                read_capped(file, declared, path)
            }
            Source::Zip { archive, .. } => {
                let mut archive = archive.lock().unwrap_or_else(|e| e.into_inner());
                let file = archive.by_index(entry.index as usize).ok()?;
                let declared = file.size();
                read_capped(file, declared, path)
            }
        }
    }

    /// Parse a JSON file; malformed files are logged and treated as missing.
    pub fn read_json(&self, path: &str) -> Option<serde_json::Value> {
        let bytes = self.read(path)?;
        match serde_json::from_slice(&bytes) {
            Ok(v) => Some(v),
            Err(e) => {
                log::warn!("invalid JSON in {path}: {e}");
                None
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    use std::io::Write;

    /// Build an in-memory pack from (path below assets/, content) pairs.
    pub fn pack(files: &[(&str, &[u8])]) -> ResourcePacks {
        let mut buf = Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            for (path, data) in files {
                w.start_file(format!("assets/{path}"), opts).unwrap();
                w.write_all(data).unwrap();
            }
            w.finish().unwrap();
        }
        let dir = std::env::temp_dir().join(format!("litestudio-assets-test-{}-{}", std::process::id(), unique()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("pack.zip");
        std::fs::write(&path, buf.into_inner()).unwrap();
        let packs = ResourcePacks::open(&[path]).unwrap();
        std::fs::remove_dir_all(&dir).ok();
        packs
    }

    fn unique() -> u64 {
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        N.fetch_add(1, Ordering::Relaxed)
    }

    /// A 16×16 RGBA PNG filled with one colour.
    pub fn png(rgba: [u8; 4]) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, 16, 16);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&rgba.repeat(256)).unwrap();
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::pack;

    #[test]
    fn later_sources_override_and_reads_work() {
        let p = pack(&[("minecraft/a.txt", b"one"), ("minecraft/b.txt", b"two")]);
        assert_eq!(p.read("minecraft/a.txt").unwrap(), b"one");
        assert!(p.read("minecraft/missing").is_none());
        assert_eq!(p.list("minecraft/").count(), 2);
    }

    #[test]
    fn oversized_entries_are_missing() {
        use std::io::Read;
        let small = vec![7u8; 1000];
        assert_eq!(super::read_capped(&small[..], u64::MAX, "x").as_deref(), Some(&small[..]));
        // A declared size of exabytes does not preallocate it.
        assert_eq!(super::read_capped(&b""[..], u64::MAX, "x"), Some(vec![]));
        let big = std::io::repeat(0).take(super::MAX_ENTRY + 1);
        assert!(super::read_capped(big, 0, "x").is_none());
        let exact = std::io::repeat(0).take(super::MAX_ENTRY);
        assert_eq!(super::read_capped(exact, 0, "x").map(|v| v.len() as u64), Some(super::MAX_ENTRY));
    }

    #[cfg(unix)]
    #[test]
    fn directories_skip_linked_folders() {
        let dir = std::env::temp_dir().join(format!("litestudio-packs-dir-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let tex = dir.join("assets/minecraft/textures");
        std::fs::create_dir_all(&tex).unwrap();
        std::fs::write(tex.join("a.png"), b"a").unwrap();
        // A link back to the root would loop forever if followed.
        std::os::unix::fs::symlink(&dir, tex.join("loop")).unwrap();
        std::os::unix::fs::symlink(tex.join("a.png"), tex.join("b.png")).unwrap();
        let p = super::ResourcePacks::open(std::slice::from_ref(&dir)).unwrap();
        std::fs::remove_dir_all(&dir).ok();
        let mut files: Vec<_> = p.list("").collect();
        files.sort_unstable();
        assert_eq!(files, ["minecraft/textures/a.png", "minecraft/textures/b.png"]);
    }
}
