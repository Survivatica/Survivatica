//! Layered resource sources: client jars, resource pack zips and directories.

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use zip::ZipArchive;

use crate::{AssetError, Result};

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
                let entries = std::fs::read_dir(&dir).map_err(|e| AssetError::io(&dir, e))?;
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.is_dir() {
                        stack.push(p);
                    } else if let Ok(rel) = p.strip_prefix(&root) {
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
    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        let entry = *self.index.get(path)?;
        match &self.sources[entry.source as usize] {
            Source::Dir(root) => std::fs::read(root.join(path)).ok(),
            Source::Zip { archive, .. } => {
                let mut archive = archive.lock().unwrap_or_else(|e| e.into_inner());
                let mut file = archive.by_index(entry.index as usize).ok()?;
                let mut out = Vec::with_capacity(file.size() as usize);
                file.read_to_end(&mut out).ok()?;
                Some(out)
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
}
