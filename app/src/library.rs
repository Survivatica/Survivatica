//! The data folder (`Survivatica/` by default): saved works, projects,
//! statistics. Opened once at start-up; what pages show is cached here and
//! refreshed after each change, so drawing a page never queries the database.

use std::path::{Path, PathBuf};

use litestudio_store::{GlobalStats, Link, Project, Store, WorkInfo};

/// Saved works listed on the home page.
const RECENT_WORKS: usize = 8;

#[derive(Default)]
pub struct Library {
    pub store: Option<Store>,
    /// Why the data folder could not be opened.
    pub error: Option<String>,
    /// Increments on every change: pages compare it to refresh their caches.
    pub rev: u64,
    pub works: Vec<WorkInfo>,
    pub projects: Vec<Project>,
    /// (project id, where it stands).
    pub links: Vec<(String, Link)>,
    pub stats: GlobalStats,
}

/// `Documents/Survivatica` in the user's home (or the home itself when there
/// is no Documents folder).
pub fn default_dir() -> PathBuf {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from);
    let base = home.map(|h| {
        let docs = h.join("Documents");
        if docs.is_dir() { docs } else { h }
    });
    base.unwrap_or_else(|| PathBuf::from(".")).join(crate::branding::NAME)
}

impl Library {
    pub fn open(dir: &Path) -> Self {
        let mut lib = Self::default();
        match Store::open(dir) {
            Ok(store) => {
                lib.store = Some(store);
                lib.import_legacy_journal();
                lib.refresh();
            }
            Err(e) => {
                log::error!("data folder {}: {e}", dir.display());
                lib.error = Some(format!("Couldn't open the data folder {}: {e}", dir.display()));
            }
        }
        lib
    }

    pub fn root(&self) -> Option<&Path> {
        self.store.as_ref().map(Store::root)
    }

    /// Reload what pages show (after a change).
    pub fn refresh(&mut self) {
        let Some(store) = &self.store else { return };
        let result = (|| -> litestudio_store::Result<()> {
            self.works = store.works(RECENT_WORKS)?;
            self.projects = store.projects()?;
            self.links = store.links()?;
            self.stats = store.global_stats()?;
            Ok(())
        })();
        if let Err(e) = result {
            log::error!("data folder: {e}");
        }
        self.rev += 1;
    }

    /// Local usage statistics; failures only go to the log.
    pub fn log(&self, kind: &str, data: serde_json::Value) {
        if cfg!(test) {
            return;
        }
        if let Some(store) = &self.store
            && let Err(e) = store.log_event(kind, &data)
        {
            log::warn!("statistics: {e}");
        }
    }

    /// Versions before the data folder kept a JSON-lines journal of the
    /// progress readings: bring it in once, then rename it.
    fn import_legacy_journal(&mut self) {
        if cfg!(test) {
            return;
        }
        let Some(path) = crate::pages::legacy_journal_path().filter(|p| p.is_file()) else { return };
        let Some(store) = &mut self.store else { return };
        match store.import_jsonl_events(&path) {
            Ok(n) => {
                log::info!("imported {n} progress readings from {}", path.display());
                let _ = std::fs::rename(&path, path.with_extension("jsonl.imported"));
            }
            Err(e) => log::warn!("importing {}: {e}", path.display()),
        }
    }
}

/// Copy the data folder `from` into `to` (which must not hold data yet).
/// The old folder is kept as it is.
pub fn copy_data(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_data(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// Show a folder in the system's file manager.
pub fn reveal(path: &Path) {
    let program = if cfg!(target_os = "windows") {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    if let Err(e) = std::process::Command::new(program).arg(path).spawn() {
        log::warn!("couldn't open {}: {e}", path.display());
    }
}
