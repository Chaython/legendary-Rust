//! Epic Games Launcher local filesystem state (EPCLFS — Epic Games Launcher LFS).
//!
//! Port of `legendary/lfs/egl.py`. Holds the launcher AppData INI config
//! (`GameUserSettings.ini`) and the ProgramData `.item` game manifests.
//!
//! Deviations:
//! - The `ini` crate re-exports `configparser` 1.x, which lowercases all
//!   section and key names when parsing and writing INI files. Python's
//!   `ConfigParser(optionxform=str)` preserves key case, so exact case
//!   cannot be preserved here; INI lookups are case-insensitive. This is the
//!   same deviation as `src/lfs/wine_helpers.rs` and `src/models/config.rs`.
//! - Manifests are serialised with `serde_json::to_string_pretty`
//!   (2-space indent, sorted keys) instead of Python's
//!   `json.dump(indent=4, sort_keys=True)`; key order is sorted in both.
//! - A missing `GameUserSettings.ini` is not an error on read, mirroring
//!   `ConfigParser.read()`.
//!
//! Manifests are read from two ProgramData locations: the legacy
//! %PROGRAMDATA%\Epic\EpicGamesLauncher\Data\Manifests and the new 'Rust
//! beta' launcher's %PROGRAMDATA%\Epic\Manifests. Both locations are
//! scanned (legacy first, new overrides on duplicate AppName); writes
//! target the new location when it exists and fall back to the legacy one.

use anyhow::{anyhow, bail, Result};
use crate::models::egl::EGLManifest;
use ini::configparser::ini::Ini;
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

/// Handle over Epic Games Launcher local state, port of Python's `EPCLFS`.
pub struct EPCLFS {
    /// Known encryption keys for JSON user data (AES-256-ECB). Empty, as in Python.
    pub data_keys: Vec<String>,
    /// `%LOCALAPPDATA%\EpicGamesLauncher\Saved\Config\Windows` (Windows only; `None` otherwise).
    pub appdata_path: Option<PathBuf>,
    /// `%PROGRAMDATA%\Epic\EpicGamesLauncher\Data\Manifests` (Windows only; `None` otherwise).
    pub programdata_path: Option<PathBuf>,
    /// `%PROGRAMDATA%\Epic\Manifests`, the new 'Rust beta' launcher manifest
    /// directory (Windows only; `None` otherwise). Takes precedence over
    /// `programdata_path` when both locations exist.
    pub programdata_path_new: Option<PathBuf>,
    /// Parsed `GameUserSettings.ini`. Note: `configparser` lowercases keys/sections (see module doc).
    pub config: Ini,
    /// Loaded manifests keyed by `AppName`.
    pub manifests: HashMap<String, Value>,
}

impl Default for EPCLFS {
    fn default() -> Self {
        Self::new()
    }
}

impl EPCLFS {
    /// Create a new `EPCLFS`, expanding the Windows environment paths.
    /// On non-Windows both paths are `None`, mirroring Python.
    pub fn new() -> Self {
        let (appdata_path, programdata_path, programdata_path_new) = if cfg!(windows) {
            (
                std::env::var("LOCALAPPDATA")
                    .ok()
                    .map(|v| PathBuf::from(v).join("EpicGamesLauncher/Saved/Config/Windows")),
                std::env::var("PROGRAMDATA")
                    .ok()
                    .map(|v| PathBuf::from(v).join("Epic/EpicGamesLauncher/Data/Manifests")),
                std::env::var("PROGRAMDATA")
                    .ok()
                    .map(|v| PathBuf::from(v).join("Epic/Manifests")),
            )
        } else {
            (None, None, None)
        };

        Self {
            data_keys: Vec::new(),
            appdata_path,
            programdata_path,
            programdata_path_new,
            config: Ini::new(),
            manifests: HashMap::new(),
        }
    }

    /// Read `GameUserSettings.ini` from `appdata_path` into `config`.
    /// Errors if the path is unset or not a directory. A missing INI file is
    /// ignored, mirroring `ConfigParser.read()`.
    pub fn read_config(&mut self) -> Result<()> {
        let appdata = self
            .appdata_path
            .as_ref()
            .ok_or_else(|| anyhow!("EGS AppData path is not set"))?;
        if !appdata.is_dir() {
            bail!("EGS AppData path does not exist");
        }

        let ini_path = appdata.join("GameUserSettings.ini");
        match fs::read_to_string(&ini_path) {
            Ok(text) => match self.config.read(text) {
                Ok(_) => Ok(()),
                Err(e) => bail!("failed to read {}: {}", ini_path.display(), e),
            },
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(e) => bail!("failed to read {}: {}", ini_path.display(), e),
        }
    }

    /// Write `config` to `GameUserSettings.ini` in `appdata_path`.
    /// Errors if the path is unset or not a directory.
    /// Serialises with no spaces around delimiters (`key=value`), matching
    /// Python's `space_around_delimiters=False`.
    pub fn save_config(&self) -> Result<()> {
        let appdata = self
            .appdata_path
            .as_ref()
            .ok_or_else(|| anyhow!("EGS AppData path is not set"))?;
        if !appdata.is_dir() {
            bail!("EGS AppData path does not exist");
        }

        let ini_path = appdata.join("GameUserSettings.ini");
        fs::write(&ini_path, self.config.writes()).map_err(|e| {
            anyhow!("failed to write {}: {}", ini_path.display(), e)
        })
    }

    /// Load `.item` manifests from both ProgramData locations into
    /// `manifests`: the legacy `programdata_path` first, then
    /// `programdata_path_new`, so new-launcher manifests override stale
    /// legacy ones on duplicate `AppName`. Each existing folder is scanned
    /// with the `.item` extension filter and sorted by filename; a missing
    /// directory is silently skipped (parity with Python). It is an error
    /// only when neither path is set.
    pub fn read_manifests(&mut self) -> Result<()> {
        let mut dirs = Vec::new();
        for root in [&self.programdata_path, &self.programdata_path_new] {
            if let Some(root) = root.as_ref() {
                if root.is_dir() {
                    dirs.push(root.clone());
                }
            }
        }
        if dirs.is_empty() {
            if self.programdata_path.is_none() && self.programdata_path_new.is_none() {
                bail!("EGS ProgramData path is not set");
            }
            return Ok(());
        }

        for programdata in dirs {
            let mut entries: Vec<_> = fs::read_dir(&programdata)?
                .filter_map(|e| e.ok())
                .collect();
            entries.sort_by_key(|e| e.file_name());

            for entry in entries {
                let name = entry.file_name().to_string_lossy().to_string();
                if !name.ends_with(".item") {
                    continue;
                }
                let text = fs::read_to_string(entry.path())?;
                let data: Value = serde_json::from_str(&text)?;
                let app_name = data
                    .get("AppName")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("manifest {name} is missing AppName"))?;
                self.manifests.insert(app_name.to_string(), data);
            }
        }

        Ok(())
    }

    /// Return all manifests as `EGLManifest` values, reading them lazily on first use.
    pub fn get_manifests(&mut self) -> Result<Vec<EGLManifest>> {
        if self.manifests.is_empty() {
            self.read_manifests()?;
        }
        self.manifests
            .values()
            .map(EGLManifest::from_json)
            .collect::<Result<Vec<_>>>()
    }

    /// Return the manifest for `app_name`, reading manifests lazily if needed.
    pub fn get_manifest(&mut self, app_name: &str) -> Result<EGLManifest> {
        if self.manifests.is_empty() {
            self.read_manifests()?;
        }
        match self.manifests.get(app_name) {
            Some(data) => EGLManifest::from_json(data),
            None => bail!("Cannot find manifest"),
        }
    }

    /// Save `manifest` to `manifests` and to `{installation_guid}.item` in the
    /// new manifest location (`programdata_path_new`) when it exists,
    /// otherwise in the legacy `programdata_path`. Bails when neither
    /// location exists.
    pub fn set_manifest(&mut self, manifest: &EGLManifest) -> Result<()> {
        let programdata = self
            .programdata_path_new
            .as_ref()
            .filter(|p| p.is_dir())
            .or(self.programdata_path.as_ref().filter(|p| p.is_dir()))
            .ok_or_else(|| anyhow!("EGS ProgramData path does not exist"))?;

        let manifest_data = manifest.to_json();
        self.manifests
            .insert(manifest.app_name.clone(), manifest_data.clone());

        let path = programdata.join(format!("{}.item", manifest.installation_guid));
        let json = serde_json::to_string_pretty(&manifest_data)?;
        fs::write(&path, json).map_err(|e| anyhow!("failed to write {}: {}", path.display(), e))?;
        Ok(())
    }

    /// Delete the manifest for `app_name` and remove its `.item` file from
    /// whichever location actually holds it (new location first, then legacy).
    /// Keeps the 'AppName is not in manifests!' error parity.
    pub fn delete_manifest(&mut self, app_name: &str) -> Result<()> {
        if self.manifests.is_empty() {
            self.read_manifests()?;
        }

        let data = self
            .manifests
            .remove(app_name)
            .ok_or_else(|| anyhow!("AppName is not in manifests!"))?;
        let manifest = EGLManifest::from_json(&data)?;

        let file_name = format!("{}.item", manifest.installation_guid);
        let mut path: Option<PathBuf> = None;
        for root in [&self.programdata_path_new, &self.programdata_path] {
            if let Some(root) = root.as_ref() {
                let candidate = root.join(&file_name);
                if candidate.is_file() {
                    path = Some(candidate);
                    break;
                }
            }
        }
        let path = path.ok_or_else(|| {
            anyhow!("manifest file '{file_name}' not found in either Epic manifest location")
        })?;
        fs::remove_file(&path).map_err(|e| anyhow!("failed to remove {}: {}", path.display(), e))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::egl::EGLManifest;
    use std::path::Path;

    fn test_manifest(app_name: &str, guid: &str, location: &str) -> EGLManifest {
        EGLManifest {
            app_name: app_name.to_string(),
            installation_guid: guid.to_string(),
            install_location: location.to_string(),
            ..Default::default()
        }
    }

    fn write_item(dir: &Path, file_name: &str, app_name: &str, guid: &str, location: &str) {
        let data = serde_json::json!({
            "AppName": app_name,
            "InstallationGuid": guid,
            "InstallLocation": location,
            "AppVersionString": "1.0.0",
        });
        std::fs::write(
            dir.join(file_name),
            serde_json::to_string_pretty(&data).unwrap(),
        )
        .unwrap();
    }

    fn temp_dir(suffix: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "legendary-egl-test-{}-{}",
            std::process::id(),
            suffix
        ));
        let _ = std::fs::remove_dir_all(&dir);
        if std::fs::create_dir_all(&dir).is_ok() {
            return dir;
        }
        // %TEMP% may not be writable from the test binary in some
        // sandboxes; fall back to a workspace-local directory.
        let dir = std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(format!("legendary-egl-test-{}-{}", std::process::id(), suffix));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create test dir");
        dir
    }

    fn cleanup(dir: &Path) {
        let _ = std::fs::remove_dir_all(dir);
    }

    fn epclfs_with(old: Option<PathBuf>, new: Option<PathBuf>) -> EPCLFS {
        let mut epclfs = EPCLFS::new();
        epclfs.programdata_path = old;
        epclfs.programdata_path_new = new;
        epclfs
    }

    #[test]
    fn read_manifests_merges_both_folders_and_new_wins() {
        let old = temp_dir("read-merge-old");
        let new = temp_dir("read-merge-new");
        write_item(&old, "AppA.item", "AppA", "guid-a", "C:/Games/AppA-old");
        write_item(&new, "AppB.item", "AppB", "guid-b", "C:/Games/AppB-new");
        // Same AppName in both locations: the new location must win.
        write_item(&new, "AppA2.item", "AppA", "guid-a-new", "C:/Games/AppA-new");

        let mut epclfs = epclfs_with(Some(old.clone()), Some(new.clone()));
        epclfs.read_manifests().unwrap();

        let manifest_a = epclfs.get_manifest("AppA").unwrap();
        assert_eq!(manifest_a.install_location, "C:/Games/AppA-new");
        assert_eq!(manifest_a.installation_guid, "guid-a-new");
        let manifest_b = epclfs.get_manifest("AppB").unwrap();
        assert_eq!(manifest_b.install_location, "C:/Games/AppB-new");
        assert_eq!(epclfs.manifests.len(), 2);

        cleanup(&old);
        cleanup(&new);
    }

    #[test]
    fn set_manifest_prefers_new_folder() {
        let old = temp_dir("set-prefer-new-old");
        let new = temp_dir("set-prefer-new-new");
        let mut epclfs = epclfs_with(Some(old.clone()), Some(new.clone()));
        let manifest = test_manifest("AppC", "guid-c", "C:/Games/AppC");
        epclfs.set_manifest(&manifest).unwrap();

        assert!(new.join("guid-c.item").is_file());
        assert!(!old.join("guid-c.item").is_file());
        assert_eq!(
            epclfs.get_manifest("AppC").unwrap().install_location,
            "C:/Games/AppC"
        );

        cleanup(&old);
        cleanup(&new);
    }

    #[test]
    fn set_manifest_falls_back_to_old_folder() {
        let old = temp_dir("set-fallback-old");
        let new = temp_dir("set-fallback-new-missing");
        let _ = std::fs::remove_dir_all(&new); // new location must not exist
        let mut epclfs = epclfs_with(Some(old.clone()), Some(new.clone()));
        let manifest = test_manifest("AppD", "guid-d", "C:/Games/AppD");
        epclfs.set_manifest(&manifest).unwrap();

        assert!(old.join("guid-d.item").is_file());
        assert!(!new.exists());

        cleanup(&old);
    }

    #[test]
    fn delete_manifest_removes_from_folder_holding_file() {
        let old = temp_dir("delete-old");
        let new = temp_dir("delete-new");
        // One file in each location.
        write_item(&new, "guid-e.item", "AppE", "guid-e", "C:/Games/AppE");
        write_item(&old, "guid-f.item", "AppF", "guid-f", "C:/Games/AppF");

        let mut epclfs = epclfs_with(Some(old.clone()), Some(new.clone()));
        epclfs.read_manifests().unwrap();

        epclfs.delete_manifest("AppE").unwrap();
        assert!(!new.join("guid-e.item").is_file());
        assert!(old.join("guid-f.item").is_file());

        epclfs.delete_manifest("AppF").unwrap();
        assert!(!old.join("guid-f.item").is_file());
        assert!(epclfs.manifests.is_empty());

        cleanup(&old);
        cleanup(&new);
    }

    #[test]
    fn missing_dirs_read_silent_set_bails() {
        let missing = temp_dir("missing-should-not-exist");
        let _ = std::fs::remove_dir_all(&missing);

        // read: neither location exists -> silent Ok.
        let mut epclfs = epclfs_with(Some(missing.clone()), Some(missing.clone()));
        assert!(epclfs.read_manifests().is_ok());

        // set: neither location exists -> bail.
        assert!(epclfs
            .set_manifest(&test_manifest("AppZ", "guid-z", "C:/Games/AppZ"))
            .is_err());

        cleanup(&missing);
    }
}
