//! Finding a Minecraft client jar on this machine, or downloading one from
//! Mojang's servers (only when the user asks for it).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::Value;

use crate::{AssetError, Result};

const MANIFEST_URL: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

/// A client jar found on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installation {
    pub jar: PathBuf,
    pub version: String,
    /// Where it was found ("Minecraft Launcher", "Prism Launcher", "Survivatica cache"...).
    pub source: String,
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from)
}

/// Per-user cache directory for Litestudio (downloaded clients live in `versions/`).
pub fn cache_dir() -> PathBuf {
    let base = if cfg!(target_os = "windows") {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        home().map(|h| h.join("Library/Caches"))
    } else {
        std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).or_else(|| home().map(|h| h.join(".cache")))
    };
    base.unwrap_or_else(std::env::temp_dir).join("litestudio")
}

/// Client jars from the usual launchers and from the Litestudio cache, newest
/// version first.
pub fn detect_installations() -> Vec<Installation> {
    let mut found = Vec::new();
    let home = home();
    let mut version_dirs: Vec<(PathBuf, &str)> = Vec::new();
    if let Some(h) = &home {
        version_dirs.push((h.join(".minecraft/versions"), "Minecraft Launcher"));
        version_dirs
            .push((h.join(".var/app/com.mojang.Minecraft/.minecraft/versions"), "Minecraft Launcher (Flatpak)"));
        version_dirs.push((h.join("Library/Application Support/minecraft/versions"), "Minecraft Launcher"));
        version_dirs.push((h.join(".local/share/ModrinthApp/meta/versions"), "Modrinth App"));
        version_dirs.push((h.join(".local/share/com.modrinth.theseus/meta/versions"), "Modrinth App"));
        version_dirs.push((h.join("Library/Application Support/ModrinthApp/meta/versions"), "Modrinth App"));
    }
    if let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from) {
        version_dirs.push((appdata.join(".minecraft/versions"), "Minecraft Launcher"));
        version_dirs.push((appdata.join("ModrinthApp/meta/versions"), "Modrinth App"));
    }
    for (dir, source) in version_dirs {
        found.extend(scan_version_dirs(&dir, source));
    }
    let mut library_dirs: Vec<(PathBuf, &str)> = Vec::new();
    if let Some(h) = &home {
        library_dirs.push((h.join(".local/share/PrismLauncher/libraries"), "Prism Launcher"));
        library_dirs.push((
            h.join(".var/app/org.prismlauncher.PrismLauncher/data/PrismLauncher/libraries"),
            "Prism Launcher (Flatpak)",
        ));
        library_dirs.push((h.join(".local/share/multimc/libraries"), "MultiMC"));
        library_dirs.push((h.join("Library/Application Support/PrismLauncher/libraries"), "Prism Launcher"));
    }
    if let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from) {
        library_dirs.push((appdata.join("PrismLauncher/libraries"), "Prism Launcher"));
    }
    for (dir, source) in library_dirs {
        found.extend(scan_maven_clients(&dir.join("com/mojang/minecraft"), source));
    }
    found.extend(cached_clients());
    found.sort_by(|a, b| compare_versions(&b.version, &a.version).then_with(|| a.jar.cmp(&b.jar)));
    found.dedup_by(|a, b| a.jar == b.jar);
    found
}

/// Clients downloaded by Litestudio.
pub fn cached_clients() -> Vec<Installation> {
    let dir = cache_dir().join("versions");
    let Ok(entries) = std::fs::read_dir(&dir) else { return Vec::new() };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "jar"))
        .filter_map(|jar| {
            let version = jar.file_stem()?.to_string_lossy().into_owned();
            Some(Installation { jar, version, source: "Survivatica cache".into() })
        })
        .collect()
}

/// `<dir>/<version>/<version>.jar` (vanilla launcher layout).
fn scan_version_dirs(dir: &Path, source: &str) -> Vec<Installation> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    entries
        .flatten()
        .filter_map(|e| {
            let version = e.file_name().to_string_lossy().into_owned();
            let jar = e.path().join(format!("{version}.jar"));
            is_plausible_client(&jar).then(|| Installation { jar, version, source: source.into() })
        })
        .collect()
}

/// `<dir>/<version>/minecraft-<version>-client.jar` (Prism/MultiMC maven layout).
fn scan_maven_clients(dir: &Path, source: &str) -> Vec<Installation> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    entries
        .flatten()
        .filter_map(|e| {
            let version = e.file_name().to_string_lossy().into_owned();
            let jar = e.path().join(format!("minecraft-{version}-client.jar"));
            is_plausible_client(&jar).then(|| Installation { jar, version, source: source.into() })
        })
        .collect()
}

/// Modded profiles often have tiny jars without assets; real clients are > 5 MB.
fn is_plausible_client(jar: &Path) -> bool {
    std::fs::metadata(jar).is_ok_and(|m| m.is_file() && m.len() > 5_000_000)
}

/// Numeric-aware version ordering ("1.21.11" > "1.21.4", "26.3" > "1.21.11").
pub fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    let parts = |s: &str| -> Vec<u64> {
        s.split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty()).filter_map(|p| p.parse().ok()).collect()
    };
    parts(a).cmp(&parts(b)).then_with(|| a.cmp(b))
}

/// HTTP agent with timeouts: ureq has none by default, so a stalled
/// connection would block forever. Each read gives up after a minute without
/// data (so cancelling is noticed), and the whole exchange after ten minutes,
/// plenty for a ~30 MB client jar.
pub fn http_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_per_read(Some(Duration::from_secs(60)))
        .timeout_global(Some(Duration::from_secs(600)))
        .build()
        .into()
}

/// Whether `version` looks like a Minecraft version id (`1.21.11`,
/// `26.4-pre-2`...), safe to use as a file name.
pub fn is_valid_version_id(version: &str) -> bool {
    !version.is_empty()
        && !version.starts_with('.')
        && version.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn get_json(url: &str) -> Result<Value> {
    let mut resp = http_agent().get(url).call().map_err(|e| AssetError::Network(e.to_string()))?;
    let text = resp.body_mut().read_to_string().map_err(|e| AssetError::Network(e.to_string()))?;
    serde_json::from_str(&text).map_err(|e| AssetError::Invalid(format!("{url}: {e}")))
}

/// (id, url of the version JSON) of every release in the manifest, newest first.
pub fn parse_manifest(manifest: &Value) -> Vec<(String, String)> {
    manifest
        .get("versions")
        .and_then(Value::as_array)
        .map(|vs| {
            vs.iter()
                .filter(|v| v.get("type").and_then(Value::as_str) == Some("release"))
                .filter_map(|v| Some((v.get("id")?.as_str()?.to_owned(), v.get("url")?.as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default()
}

/// (url, sha1, size) of the client jar in a version JSON.
pub fn parse_client_download(version_json: &Value) -> Option<(String, String, u64)> {
    let c = version_json.get("downloads")?.get("client")?;
    Some((c.get("url")?.as_str()?.to_owned(), c.get("sha1")?.as_str()?.to_owned(), c.get("size")?.as_u64()?))
}

/// Release versions available from Mojang, newest first (network).
pub fn list_release_versions() -> Result<Vec<String>> {
    Ok(parse_manifest(&get_json(MANIFEST_URL)?).into_iter().map(|(id, _)| id).collect())
}

pub fn sha1_file(path: &Path) -> Result<String> {
    let mut f = std::fs::File::open(path).map_err(|e| AssetError::io(path, e))?;
    let mut h = sha1_smol::Sha1::new();
    let mut buf = vec![0; 1 << 16];
    loop {
        let n = f.read(&mut buf).map_err(|e| AssetError::io(path, e))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.digest().to_string())
}

/// Download the official client jar of `version` into `cache_dir()/versions`,
/// verifying its SHA-1. Reuses a previous valid download (a `.sha1` sidecar
/// records the verified hash, so no network is needed then).
pub fn download_client(version: &str, progress: &dyn Fn(f32), cancel: &AtomicBool) -> Result<PathBuf> {
    // The id becomes a file name: no separators, no `..`.
    if !is_valid_version_id(version) {
        return Err(AssetError::UnknownVersion(version.to_owned()));
    }
    let dir = cache_dir().join("versions");
    std::fs::create_dir_all(&dir).map_err(|e| AssetError::io(&dir, e))?;
    let jar = dir.join(format!("{version}.jar"));
    let sidecar = dir.join(format!("{version}.jar.sha1"));
    if jar.is_file()
        && let Ok(expected) = std::fs::read_to_string(&sidecar)
        && sha1_file(&jar)? == expected.trim()
    {
        progress(1.0);
        return Ok(jar);
    }

    let manifest = get_json(MANIFEST_URL)?;
    let version_url = manifest
        .get("versions")
        .and_then(Value::as_array)
        .and_then(|vs| vs.iter().find(|v| v.get("id").and_then(Value::as_str) == Some(version)))
        .and_then(|v| v.get("url")?.as_str().map(str::to_owned))
        .ok_or_else(|| AssetError::UnknownVersion(version.to_owned()))?;
    let (url, sha1, size) = parse_client_download(&get_json(&version_url)?)
        .ok_or_else(|| AssetError::Invalid(format!("no client download for {version}")))?;

    if jar.is_file() && sha1_file(&jar)? == sha1 {
        std::fs::write(&sidecar, &sha1).map_err(|e| AssetError::io(&sidecar, e))?;
        progress(1.0);
        return Ok(jar);
    }

    let part = dir.join(format!("{version}.jar.part"));
    let result = (|| -> Result<()> {
        let resp = http_agent().get(&url).call().map_err(|e| AssetError::Network(e.to_string()))?;
        let mut reader = resp.into_body().into_reader();
        let mut file = std::fs::File::create(&part).map_err(|e| AssetError::io(&part, e))?;
        let mut hasher = sha1_smol::Sha1::new();
        let mut buf = vec![0; 1 << 16];
        let mut done = 0u64;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(AssetError::Cancelled);
            }
            let n = reader.read(&mut buf).map_err(|e| AssetError::Network(e.to_string()))?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).map_err(|e| AssetError::io(&part, e))?;
            hasher.update(&buf[..n]);
            done += n as u64;
            if done > size {
                return Err(AssetError::Invalid(format!("{url}: more than the {size} bytes announced")));
            }
            progress((done as f32 / size.max(1) as f32).min(1.0));
        }
        file.flush().map_err(|e| AssetError::io(&part, e))?;
        if hasher.digest().to_string() != sha1 {
            return Err(AssetError::Checksum(url.clone()));
        }
        Ok(())
    })();
    if let Err(e) = result {
        std::fs::remove_file(&part).ok();
        return Err(e);
    }
    std::fs::rename(&part, &jar).map_err(|e| AssetError::io(&jar, e))?;
    std::fs::write(&sidecar, &sha1).map_err(|e| AssetError::io(&sidecar, e))?;
    progress(1.0);
    Ok(jar)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn version_ordering() {
        use std::cmp::Ordering::*;
        assert_eq!(compare_versions("1.21.11", "1.21.4"), Greater);
        assert_eq!(compare_versions("26.3", "1.21.11"), Greater);
        assert_eq!(compare_versions("1.21", "1.21.1"), Less);
    }

    #[test]
    fn manifest_parsing() {
        let m = json!({"versions": [
            {"id": "26.4-pre-2", "type": "snapshot", "url": "u0"},
            {"id": "26.3", "type": "release", "url": "u1"},
            {"id": "1.21.11", "type": "release", "url": "u2"}
        ]});
        assert_eq!(parse_manifest(&m), vec![("26.3".into(), "u1".into()), ("1.21.11".into(), "u2".into())]);
        let v = json!({"downloads": {"client": {"url": "https://x/client.jar", "sha1": "abc", "size": 42}}});
        assert_eq!(parse_client_download(&v), Some(("https://x/client.jar".into(), "abc".into(), 42)));
    }

    #[test]
    fn version_ids_are_safe_file_names() {
        for ok in ["1.21.11", "26.4-pre-2", "1.8.9", "23w13a_or_b", "rd-132211"] {
            assert!(is_valid_version_id(ok), "{ok}");
        }
        for bad in ["", "..", ".", "../evil", "1.21/../../x", "a\\b", "1.21 ", "é", ".hidden"] {
            assert!(!is_valid_version_id(bad), "{bad}");
        }
        let cancel = AtomicBool::new(false);
        assert!(matches!(download_client("../../etc", &|_| {}, &cancel), Err(AssetError::UnknownVersion(_))));
    }

    #[test]
    fn sha1_of_file() {
        let dir = std::env::temp_dir().join(format!("litestudio-sha1-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("x");
        std::fs::write(&f, b"abc").unwrap();
        assert_eq!(sha1_file(&f).unwrap(), "a9993e364706816aba3e25717850c26c9cd0d89d");
        std::fs::remove_dir_all(&dir).ok();
    }
}
