//! Updates: compare with the latest GitHub Release and, when it is newer,
//! download the executable for this system and swap it in place (the old one
//! is renamed, then removed at the next start). The new version runs after a
//! restart.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use sha2::{Digest, Sha256};

const LATEST: &str = "https://api.github.com/repos/Survivatica/Survivatica/releases/latest";
/// Release asset for this system.
#[cfg(windows)]
const ASSET: &str = "Survivatica.exe";
#[cfg(not(windows))]
const ASSET: &str = "survivatica-linux-x86_64";
/// No executable of ours is this big: anything larger is refused.
const MAX_SIZE: u64 = 512 << 20;

/// This build's version.
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: String,
    /// Release page (notes).
    pub page: String,
    url: String,
    size: u64,
    /// Hex SHA-256 of the asset, when GitHub gives it.
    sha256: Option<String>,
}

/// `"v1.2.3"` or `"1.2.3"` → (1, 2, 3).
fn parse_version(v: &str) -> Option<(u32, u32, u32)> {
    let mut parts = v.trim().trim_start_matches('v').split('.').map(|p| p.parse::<u32>().ok());
    Some((parts.next()??, parts.next()??, parts.next().unwrap_or(Some(0))?))
}

/// Is `other` newer than `current`?
fn is_newer(other: &str, current: &str) -> bool {
    matches!((parse_version(other), parse_version(current)), (Some(o), Some(c)) if o > c)
}

/// The release described by GitHub's JSON, if it has an executable for us.
fn release_from(json: &serde_json::Value) -> Option<Release> {
    let tag = json.get("tag_name")?.as_str()?;
    let asset =
        json.get("assets")?.as_array()?.iter().find(|a| a.get("name").and_then(|n| n.as_str()) == Some(ASSET))?;
    Some(Release {
        version: tag.trim_start_matches('v').to_owned(),
        page: json.get("html_url").and_then(|u| u.as_str()).unwrap_or_default().to_owned(),
        url: asset.get("browser_download_url")?.as_str()?.to_owned(),
        size: asset.get("size").and_then(|s| s.as_u64()).unwrap_or(0),
        sha256: asset
            .get("digest")
            .and_then(|d| d.as_str())
            .and_then(|d| d.strip_prefix("sha256:"))
            .map(str::to_ascii_lowercase),
    })
}

/// The latest release when it is newer than this build.
pub fn check() -> Result<Option<Release>, String> {
    let agent = litestudio_assets::install::http_agent();
    let mut resp = agent
        .get(LATEST)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", "Survivatica-updater")
        .call()
        .map_err(|e| format!("vérification des mises à jour impossible : {e}"))?;
    let text = resp.body_mut().read_to_string().map_err(|e| e.to_string())?;
    let json: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok(release_from(&json).filter(|r| is_newer(&r.version, CURRENT)))
}

/// `<exe>.old`: the previous executable, kept until the next start.
fn old_path(exe: &Path) -> PathBuf {
    let mut name = exe.file_name().unwrap_or_default().to_os_string();
    name.push(".old");
    exe.with_file_name(name)
}

/// Remove the executable left by the last update.
pub fn clean_previous() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(old_path(&exe));
    }
}

/// Download `release` and put it in place of the running executable.
/// Returns the executable to restart.
pub fn install(release: &Release, cancel: &AtomicBool, progress: &dyn Fn(f32)) -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    // Next to the executable: same disk, so the swap is a rename.
    let part = exe.with_extension("download");
    let result = download(release, &part, cancel, progress).and_then(|()| swap(&exe, &part));
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result.map(|()| exe)
}

fn download(release: &Release, part: &Path, cancel: &AtomicBool, progress: &dyn Fn(f32)) -> Result<(), String> {
    if release.size > MAX_SIZE {
        return Err("fichier de mise à jour anormalement gros".into());
    }
    let resp = litestudio_assets::install::http_agent()
        .get(&release.url)
        .header("User-Agent", "Survivatica-updater")
        .call()
        .map_err(|e| format!("téléchargement impossible : {e}"))?;
    let mut reader = resp.into_body().into_reader();
    let mut file = std::fs::File::create(part).map_err(|e| denied(part, &e))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0; 1 << 16];
    let mut done = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("mise à jour annulée".into());
        }
        let n = reader.read(&mut buf).map_err(|e| format!("téléchargement interrompu : {e}"))?;
        if n == 0 {
            break;
        }
        done += n as u64;
        if done > MAX_SIZE || (release.size > 0 && done > release.size) {
            return Err("le fichier reçu est plus gros qu'annoncé".into());
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        if release.size > 0 {
            progress(done as f32 / release.size as f32);
        }
    }
    file.sync_all().map_err(|e| e.to_string())?;
    if release.size > 0 && done != release.size {
        return Err("téléchargement incomplet".into());
    }
    if let Some(expected) = &release.sha256 {
        let got: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if &got != expected {
            return Err("le fichier téléchargé ne correspond pas à l'empreinte publiée".into());
        }
    }
    Ok(())
}

/// Put `part` where `exe` is. A running executable can be renamed (even on
/// Windows), not overwritten: move it aside first.
fn swap(exe: &Path, part: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(part, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    let old = old_path(exe);
    let _ = std::fs::remove_file(&old);
    std::fs::rename(exe, &old).map_err(|e| denied(exe, &e))?;
    if let Err(e) = std::fs::rename(part, exe) {
        // Put the current version back.
        let _ = std::fs::rename(&old, exe);
        return Err(denied(exe, &e));
    }
    Ok(())
}

fn denied(path: &Path, e: &std::io::Error) -> String {
    format!(
        "impossible de remplacer {} ({e}) : télécharge la nouvelle version depuis la page de la release",
        path.display()
    )
}

/// Start the new executable (same arguments), for the caller to then quit.
pub fn restart(exe: &Path) -> Result<(), String> {
    std::process::Command::new(exe).args(std::env::args_os().skip(1)).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_numerically() {
        assert!(is_newer("v0.1.10", "0.1.9"));
        assert!(is_newer("0.2.0", "0.1.11"));
        assert!(is_newer("1.0", "0.9.9"));
        assert!(!is_newer("v0.1.1", "0.1.1"));
        assert!(!is_newer("0.1.0", "0.1.1"));
        assert!(!is_newer("nightly", "0.1.1"));
    }

    #[test]
    fn release_json_gives_this_systems_executable() {
        let json = serde_json::json!({
            "tag_name": "v0.2.0",
            "html_url": "https://github.com/Survivatica/Survivatica/releases/tag/v0.2.0",
            "assets": [
                {"name": "other.zip", "browser_download_url": "https://x/other.zip", "size": 1},
                {"name": ASSET, "browser_download_url": "https://x/bin", "size": 1234, "digest": "sha256:ABCD"}
            ]
        });
        let r = release_from(&json).unwrap();
        assert_eq!((r.version.as_str(), r.url.as_str(), r.size), ("0.2.0", "https://x/bin", 1234));
        assert_eq!(r.sha256.as_deref(), Some("abcd"));
        let without = serde_json::json!({"tag_name": "v0.2.0", "assets": [{"name": "other.zip"}]});
        assert!(release_from(&without).is_none(), "no executable for this system");
    }

    #[test]
    fn swapping_keeps_the_old_executable_aside() {
        let dir = std::env::temp_dir().join(format!("survivatica-update-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("survivatica");
        let part = dir.join("survivatica.download");
        std::fs::write(&exe, b"old").unwrap();
        std::fs::write(&part, b"new").unwrap();
        swap(&exe, &part).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        assert_eq!(std::fs::read(old_path(&exe)).unwrap(), b"old");
        assert!(!part.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
