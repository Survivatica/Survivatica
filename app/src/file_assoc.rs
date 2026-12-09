//! Open `.litematic` files with Survivatica (double click in the file
//! manager), for the current user only — nothing system-wide, no admin
//! rights:
//!
//! * Linux: a MIME type for `*.litematic`, a desktop entry pointing at this
//!   executable, and Survivatica as its default application (freedesktop
//!   `mimeapps.list`);
//! * Windows: a `Survivatica.Litematic` file type in the user's registry
//!   classes, the default for `.litematic` (unless the user picked another
//!   application in Windows' own "Open with" dialog, which then wins).
//!
//! The executable path is written down: when Survivatica moves (or updates
//! to another place), registering again keeps the association working.

use std::path::{Path, PathBuf};

pub const MIME: &str = "application/x-litematic";
const DESKTOP: &str = "survivatica.desktop";

/// This executable, as the association should point at it.
pub fn current_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    // On Windows, canonical paths start with `\\?\`: keep the plain one.
    if cfg!(windows) { Some(exe) } else { Some(exe.canonicalize().unwrap_or(exe)) }
}

/// Make Survivatica open `.litematic` files.
pub fn register(exe: &Path) -> Result<(), String> {
    platform::register(exe)
}

/// Survivatica (this executable) opens `.litematic` files.
pub fn is_registered(exe: &Path) -> bool {
    platform::is_registered(exe)
}

// ------------------------------------------------------------------ Linux

/// `mimeapps.list` with Survivatica as the default for `.litematic` files,
/// the rest kept as it is.
#[cfg_attr(not(unix), allow(dead_code))]
fn with_default_app(mimeapps: &str) -> String {
    let entry = format!("{MIME}={DESKTOP};");
    let mut out: Vec<String> = Vec::new();
    let (mut in_defaults, mut done) = (false, false);
    for line in mimeapps.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            if in_defaults && !done {
                out.push(entry.clone());
                done = true;
            }
            in_defaults = t == "[Default Applications]";
        } else if in_defaults && t.split_once('=').is_some_and(|(k, _)| k.trim() == MIME) {
            if !done {
                out.push(entry.clone());
                done = true;
            }
            continue;
        }
        out.push(line.to_owned());
    }
    if !done {
        if !in_defaults {
            if out.last().is_some_and(|l| !l.trim().is_empty()) {
                out.push(String::new());
            }
            out.push("[Default Applications]".into());
        }
        out.push(entry);
    }
    out.join("\n") + "\n"
}

/// `Exec=` value running `exe` on the opened file (desktop entry quoting).
#[cfg_attr(not(unix), allow(dead_code))]
fn exec_line(exe: &Path) -> String {
    let mut quoted = String::from("\"");
    for c in exe.to_string_lossy().chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    format!("{quoted} %f")
}

#[cfg(unix)]
mod platform {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use super::{DESKTOP, MIME, exec_line, with_default_app};

    fn home() -> Option<PathBuf> {
        std::env::var_os("HOME").map(PathBuf::from)
    }

    fn xdg(var: &str, fallback: &str) -> Option<PathBuf> {
        std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| Some(home()?.join(fallback)))
    }

    fn data_home() -> Option<PathBuf> {
        xdg("XDG_DATA_HOME", ".local/share")
    }

    fn config_home() -> Option<PathBuf> {
        xdg("XDG_CONFIG_HOME", ".config")
    }

    const MIME_XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<mime-info xmlns="http://www.freedesktop.org/standards/shared-mime-info">
  <mime-type type="application/x-litematic">
    <comment>Litematica schematic</comment>
    <generic-icon name="survivatica"/>
    <glob pattern="*.litematic"/>
  </mime-type>
</mime-info>
"#;

    fn desktop_entry(exe: &Path) -> String {
        format!(
            "[Desktop Entry]\nType=Application\nName=Survivatica\nGenericName=Litematica schematic studio\n\
             Comment=Get your Litematica schematics ready to build in survival\nExec={}\nIcon=survivatica\n\
             Terminal=false\nCategories=Graphics;3DGraphics;Game;\nMimeType={MIME};\nStartupWMClass=survivatica\n",
            exec_line(exe)
        )
    }

    /// Run a helper of the desktop, if it is installed (failures are logged:
    /// the files written are what matters).
    fn run(program: &str, args: &[&str]) -> bool {
        match Command::new(program).args(args).output() {
            Ok(o) if o.status.success() => true,
            Ok(o) => {
                log::info!("{program}: {}", String::from_utf8_lossy(&o.stderr).trim());
                false
            }
            Err(e) => {
                log::info!("{program}: {e}");
                false
            }
        }
    }

    fn write(path: &Path, content: &[u8]) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::write(path, content).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn register(exe: &Path) -> Result<(), String> {
        let data = data_home().ok_or("no home folder")?;
        let mime = data.join("mime");
        write(&mime.join("packages/survivatica-litematic.xml"), MIME_XML.as_bytes())?;
        run("update-mime-database", &[&mime.to_string_lossy()]);
        let icon = data.join("icons/hicolor/256x256/apps/survivatica.png");
        if !icon.exists() {
            write(&icon, crate::branding::LOGO_256)?;
        }
        let apps = data.join("applications");
        write(&apps.join(DESKTOP), desktop_entry(exe).as_bytes())?;
        run("update-desktop-database", &[&apps.to_string_lossy()]);
        if !run("xdg-mime", &["default", DESKTOP, MIME]) {
            // No xdg-utils: write the default ourselves.
            let list = config_home().ok_or("no home folder")?.join("mimeapps.list");
            let text = std::fs::read_to_string(&list).unwrap_or_default();
            write(&list, with_default_app(&text).as_bytes())?;
        }
        Ok(())
    }

    pub fn is_registered(exe: &Path) -> bool {
        let Some(data) = data_home() else { return false };
        let entry = std::fs::read_to_string(data.join("applications").join(DESKTOP)).unwrap_or_default();
        let points_here = entry.lines().any(|l| l == format!("Exec={}", exec_line(exe)));
        let default = config_home()
            .and_then(|c| std::fs::read_to_string(c.join("mimeapps.list")).ok())
            .is_some_and(|t| t.lines().any(|l| l.trim().starts_with(&format!("{MIME}={DESKTOP}"))));
        points_here && default
    }
}

// ------------------------------------------------------------------ Windows

#[cfg(windows)]
mod platform {
    use std::os::windows::process::CommandExt;
    use std::path::Path;
    use std::process::Command;

    const PROG_ID: &str = "Survivatica.Litematic";
    const CLASSES: &str = r"HKCU\Software\Classes";
    /// No console window flashing for `reg.exe`.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    fn reg(args: &[&str]) -> Result<String, String> {
        let out = Command::new("reg")
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("reg: {e}"))?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
        }
    }

    fn set(key: &str, value: Option<&str>, data: &str) -> Result<(), String> {
        let mut args = vec!["add", key];
        match value {
            Some(v) => args.extend(["/v", v]),
            None => args.push("/ve"),
        }
        args.extend(["/d", data, "/f"]);
        reg(&args).map(|_| ())
    }

    fn command(exe: &Path) -> String {
        format!("\"{}\" \"%1\"", exe.display())
    }

    pub fn register(exe: &Path) -> Result<(), String> {
        let class = format!(r"{CLASSES}\{PROG_ID}");
        set(&class, None, "Litematica schematic")?;
        set(&format!(r"{class}\DefaultIcon"), None, &format!("\"{}\",0", exe.display()))?;
        set(&format!(r"{class}\shell\open\command"), None, &command(exe))?;
        set(&format!(r"{CLASSES}\.litematic"), None, PROG_ID)?;
        let open_with = format!(r"{CLASSES}\.litematic\OpenWithProgids");
        reg(&["add", open_with.as_str(), "/v", PROG_ID, "/t", "REG_NONE", "/f"])?;
        Ok(())
    }

    pub fn is_registered(exe: &Path) -> bool {
        let (open_key, ext_key) =
            (format!(r"{CLASSES}\{PROG_ID}\shell\open\command"), format!(r"{CLASSES}\.litematic"));
        let open = reg(&["query", open_key.as_str(), "/ve"]);
        let ext = reg(&["query", ext_key.as_str(), "/ve"]);
        open.is_ok_and(|o| o.contains(&command(exe))) && ext.is_ok_and(|o| o.contains(PROG_ID))
    }
}

#[cfg(not(any(unix, windows)))]
mod platform {
    use std::path::Path;

    pub fn register(_: &Path) -> Result<(), String> {
        Err("not supported on this system".into())
    }

    pub fn is_registered(_: &Path) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_app_is_set_once_and_the_rest_kept() {
        let empty = with_default_app("");
        assert_eq!(empty, "[Default Applications]\napplication/x-litematic=survivatica.desktop;\n");
        let other = "[Added Associations]\ntext/plain=gedit.desktop;\n\n[Default Applications]\n\
                     text/html=firefox.desktop;\napplication/x-litematic=other.desktop;\n\n[Removed Associations]\n";
        let out = with_default_app(other);
        assert!(out.contains("text/plain=gedit.desktop;"));
        assert!(out.contains("text/html=firefox.desktop;"));
        assert!(!out.contains("other.desktop"));
        assert_eq!(out.matches("application/x-litematic=").count(), 1);
        assert!(out.contains("[Removed Associations]"));
        // Defaults section without the entry, then another section.
        let out = with_default_app("[Default Applications]\ntext/html=firefox.desktop;\n[Other]\nx=y\n");
        let defaults = out.split("[Other]").next().unwrap();
        assert!(defaults.contains("application/x-litematic=survivatica.desktop;"));
        // No defaults section yet.
        let out = with_default_app("[Added Associations]\na=b;\n");
        assert!(out.ends_with("[Default Applications]\napplication/x-litematic=survivatica.desktop;\n"));
    }

    #[test]
    fn exec_lines_are_quoted() {
        assert_eq!(exec_line(Path::new("/opt/My Apps/survivatica")), "\"/opt/My Apps/survivatica\" %f");
        assert_eq!(exec_line(Path::new("/a$b/s")), "\"/a\\$b/s\" %f");
    }
}
