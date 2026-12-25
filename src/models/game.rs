//! Game, install and save-game models, ported from legendary/models/game.py.
//!
//! Game and InstalledGame carry #[derive(Serialize)] so they can be
//! (de)serialized to JSON the same way the Python code does
//! (Game.__dict__, InstalledGame persisted by lfs/lgndry). Field names
//! are snake_case, matching the Python JSON keys verbatim.
//!
//! Deviations:
//! * SaveGameStatus/VerifyResult are serialized by serde as variant names
//!   (strings); Python's Enum carries integer values (0..=3). Use
//!   status as i32 / result as i32 when the numeric value is needed.
//! * Achievements sub-structures (achievement sets, platinum rarity)
//!   are kept as raw serde_json::Value and the potentially large individual
//!   achievements list as compact RawJson text, mirroring Python storing the
//!   parsed JSON sub-dicts verbatim while avoiding per-achievement Value trees.

use log::warn;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A JSON value stored as compact JSON text instead of a parsed
/// `serde_json::Value` tree.
///
/// The Python build keeps catalog dicts at roughly 2.8x their JSON size;
/// serde_json `Value` trees cost ~4.5x (BTreeMap nodes, per-string buffers,
/// 32-byte Value enum). Holding parsed trees for every game and DLC made
/// `list` cost ~250 MB for ~55 MB of metadata files. Keeping the canonical
/// compact JSON instead makes resident data ~1x JSON size, which is less
/// than Python, while still serializing byte-identically: `from_json`
/// stores `serde_json::to_string(&Value)` (already sorted keys) and
/// `Serialize` parses the single value back only for the game currently
/// being emitted/saved. Callers that need to inspect fields call
/// [`RawJson::value`] for a transient tree.
#[derive(Debug, Clone)]
pub struct RawJson {
    raw: Box<str>,
}

impl Default for RawJson {
    fn default() -> Self {
        Self {
            raw: "{}".to_string().into_boxed_str(),
        }
    }
}

impl RawJson {
    pub fn from_value(value: &serde_json::Value) -> Self {
        let text = serde_json::to_string(value).unwrap_or_else(|_| "null".to_string());
        Self {
            raw: text.into_boxed_str(),
        }
    }

    /// Empty JSON array (used for optional list fields).
    pub fn empty_array() -> Self {
        Self {
            raw: "[]".to_string().into_boxed_str(),
        }
    }

    /// Parse the stored JSON into a transient `Value`. Callers must not keep
    /// the returned tree around for whole-library iteration (that would
    /// reintroduce the per-game Value-tree residency this type avoids).
    pub fn value(&self) -> serde_json::Value {
        match serde_json::from_str(&self.raw) {
            Ok(v) => v,
            Err(e) => {
                warn!("Failed to parse RawJson: {e}");
                serde_json::Value::Null
            }
        }
    }

    /// Raw compact JSON text (for inspection/tests).
    pub fn raw(&self) -> &str {
        &self.raw
    }
}

impl From<serde_json::Value> for RawJson {
    fn from(value: serde_json::Value) -> Self {
        Self::from_value(&value)
    }
}

impl Serialize for RawJson {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        let value: serde_json::Value =
            serde_json::from_str(&self.raw).map_err(serde::ser::Error::custom)?;
        value.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for RawJson {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = serde_json::Value::deserialize(deserializer)?;
        Ok(Self::from_value(&value))
    }
}

/// Alias used for `Game.metadata`.
pub type Metadata = RawJson;

fn as_str(value: &serde_json::Value, key: &str) -> String {
    value
        .get(key)
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string()
}

fn str_array(value: &serde_json::Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

/// True only when the JSON value is the boolean true — matches Python's
/// json.get(key, False) is True.
fn bool_true(value: &serde_json::Value, key: &str) -> bool {
    value.get(key).and_then(|v| v.as_bool()).unwrap_or(false)
}

/// App asset data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameAsset {
    pub app_name: String,
    pub asset_id: String,
    pub build_version: String,
    pub catalog_item_id: String,
    pub label_name: String,
    pub namespace: String,
    /// Per-asset catalog metadata. Never read inside legendary, but part of
    /// the `list --json` / assets.json output contract: Python's GameAsset
    /// carries `metadata` and serializes it, and wrappers (WMT) read asset
    /// entries and assets.json directly. Removal was memory-neutral, so the
    /// field stays for compatibility.
    pub metadata: serde_json::Value,
    pub sidecar_rev: i64,
}

impl Default for GameAsset {
    fn default() -> Self {
        Self {
            app_name: String::new(),
            asset_id: String::new(),
            build_version: String::new(),
            catalog_item_id: String::new(),
            label_name: String::new(),
            namespace: String::new(),
            metadata: serde_json::Value::Object(serde_json::Map::new()),
            sidecar_rev: 0,
        }
    }
}

impl GameAsset {
    pub fn from_egs_json(value: &serde_json::Value) -> Self {
        Self {
            app_name: as_str(value, "appName"),
            asset_id: as_str(value, "assetId"),
            build_version: as_str(value, "buildVersion"),
            catalog_item_id: as_str(value, "catalogItemId"),
            label_name: as_str(value, "labelName"),
            namespace: as_str(value, "namespace"),
            metadata: value
                .get("metadata")
                .cloned()
                .unwrap_or_else(|| serde_json::Value::Object(serde_json::Map::new())),
            sidecar_rev: value.get("sidecarRvn").and_then(|v| v.as_i64()).unwrap_or(0),
        }
    }

    pub fn from_json(value: &serde_json::Value) -> Self {
        Self {
            app_name: as_str(value, "app_name"),
            asset_id: as_str(value, "asset_id"),
            build_version: as_str(value, "build_version"),
            catalog_item_id: as_str(value, "catalog_item_id"),
            label_name: as_str(value, "label_name"),
            namespace: as_str(value, "namespace"),
            metadata: value
                .get("metadata")
                .cloned()
                .unwrap_or_else(|| serde_json::Value::Object(serde_json::Map::new())),
            sidecar_rev: value.get("sidecar_rev").and_then(|v| v.as_i64()).unwrap_or(0),
        }
    }
}

/// App sidecar data.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Sidecar {
    pub config: serde_json::Value,
    pub rev: i64,
}

impl Sidecar {
    pub fn from_json(value: &serde_json::Value) -> Self {
        Self {
            config: value
                .get("config")
                .cloned()
                .unwrap_or_else(|| serde_json::Value::Object(serde_json::Map::new())),
            rev: value.get("rev").and_then(|v| v.as_i64()).unwrap_or(0),
        }
    }
}

/// Achievement data as returned by the EGS achievements endpoint.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Achievements {
    pub namespace: String,
    pub total_achievements: i64,
    pub total_product_xp: i64,
    pub achievement_sets: Vec<serde_json::Value>,
    pub platinum_rarity: serde_json::Value,
    /// Achievement definitions (19.8 MB of the 55 MB metadata DB) kept as
    /// compact JSON text; parsed only by `get_achievements`.
    pub achievements: RawJson,
}

impl Achievements {
    pub fn from_egs_json(value: &serde_json::Value) -> Self {
        let record = value
            .get("data")
            .and_then(|v| v.get("Achievement"))
            .and_then(|v| v.get("productAchievementsRecordBySandbox"))
            .unwrap_or(&serde_json::Value::Null);
        Self {
            namespace: as_str(record, "sandboxId"),
            total_achievements: record.get("totalAchievements").and_then(|v| v.as_i64()).unwrap_or(0),
            total_product_xp: record.get("totalProductXP").and_then(|v| v.as_i64()).unwrap_or(0),
            achievement_sets: record
                .get("achievementSets")
                .and_then(|v| v.as_array())
                .map(|arr| arr.to_vec())
                .unwrap_or_default(),
            platinum_rarity: record
                .get("platinumRarity")
                .cloned()
                .unwrap_or_else(|| serde_json::Value::Object(serde_json::Map::new())),
            achievements: match record.get("achievements") {
                Some(value) if value.is_array() => RawJson::from_value(value),
                _ => RawJson::empty_array(),
            },
        }
    }

    pub fn from_json(value: &serde_json::Value) -> Self {
        Self {
            namespace: as_str(value, "namespace"),
            total_achievements: value.get("total_achievements").and_then(|v| v.as_i64()).unwrap_or(0),
            total_product_xp: value.get("total_product_xp").and_then(|v| v.as_i64()).unwrap_or(0),
            achievement_sets: value
                .get("achievement_sets")
                .and_then(|v| v.as_array())
                .map(|arr| arr.to_vec())
                .unwrap_or_default(),
            platinum_rarity: value
                .get("platinum_rarity")
                .cloned()
                .unwrap_or_else(|| serde_json::Value::Object(serde_json::Map::new())),
            achievements: match value.get("achievements") {
                Some(value) if value.is_array() => RawJson::from_value(value),
                _ => RawJson::empty_array(),
            },
        }
    }
}

/// Combination of app asset and app metadata as stored on disk.
#[derive(Debug, Clone, Serialize)]
pub struct Game {
    pub app_name: String,
    pub app_title: String,
    pub asset_infos: HashMap<String, GameAsset>,
    pub base_urls: Vec<String>,
    pub metadata: Metadata,
    pub sidecar: Option<Sidecar>,
    pub achievements: Option<Achievements>,
}

impl Game {
    pub fn app_version(&self, platform: &str) -> Option<&str> {
        self.asset_infos.get(platform).map(|a| a.build_version.as_str())
    }

    pub fn is_dlc(&self) -> bool {
        let metadata = self.metadata.value();
        metadata.is_object() && metadata.get("mainGameItem").is_some()
    }

    pub fn is_ubisoft_game(&self) -> bool {
        matches!(
            self.third_party_store().as_deref(),
            Some("ubisoftconnect")
        )
    }

    pub fn is_origin_game(&self) -> bool {
        matches!(
            self.third_party_store().as_deref(),
            Some("origin") | Some("the ea app")
        )
    }

    pub fn third_party_store(&self) -> Option<String> {
        let metadata = self.metadata.value();
        let custom_attributes = metadata.get("customAttributes")?.as_object()?;
        let get_value = |key: &str| {
            custom_attributes
                .get(key)
                .and_then(|v| v.get("value"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
        };
        let store = get_value("ThirdPartyManagedApp");
        if matches!(&store, Some(s) if !s.is_empty()) {
            return store;
        }
        get_value("ThirdPartyManagedProvider")
    }

    pub fn partner_link_type(&self) -> Option<String> {
        let metadata = self.metadata.value();
        metadata
            .get("customAttributes")?
            .as_object()?
            .get("partnerLinkType")?
            .get("value")?
            .as_str()
            .map(|s| s.to_string())
    }

    pub fn partner_link_id(&self) -> Option<String> {
        let metadata = self.metadata.value();
        metadata
            .get("customAttributes")?
            .as_object()?
            .get("partnerLinkId")?
            .get("value")?
            .as_str()
            .map(|s| s.to_string())
    }

    pub fn supports_cloud_saves(&self) -> bool {
        let metadata = self.metadata.value();
        metadata
            .get("customAttributes")
            .and_then(|v| v.get("CloudSaveFolder"))
            .is_some_and(|v| !v.is_null())
    }

    pub fn supports_mac_cloud_saves(&self) -> bool {
        let metadata = self.metadata.value();
        metadata
            .get("customAttributes")
            .and_then(|v| v.get("CloudSaveFolder_MAC"))
            .is_some_and(|v| !v.is_null())
    }

    pub fn additional_command_line(&self) -> Option<String> {
        let metadata = self.metadata.value();
        metadata
            .get("customAttributes")?
            .as_object()?
            .get("AdditionalCommandLine")?
            .get("value")?
            .as_str()
            .map(|s| s.to_string())
    }

    pub fn is_launchable_addon(&self) -> bool {
        let metadata = self.metadata.value();
        metadata
            .get("categories")
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().any(|m| m.get("path").and_then(|v| v.as_str()) == Some("addons/launchable")))
            .unwrap_or(false)
    }

    pub fn catalog_item_id(&self) -> Option<String> {
        let metadata = self.metadata.value();
        metadata.get("id").and_then(|v| v.as_str()).map(|s| s.to_string())
    }

    pub fn namespace(&self) -> Option<String> {
        let metadata = self.metadata.value();
        metadata
            .get("namespace")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
    }

    pub fn from_json(value: &serde_json::Value) -> Self {
        let metadata = value
            .get("metadata")
            .map(Metadata::from_value)
            .unwrap_or_default();
        let mut asset_infos = HashMap::new();
        if let Some(infos) = value.get("asset_infos").and_then(|v| v.as_object()) {
            for (k, v) in infos {
                asset_infos.insert(k.clone(), GameAsset::from_json(v));
            }
        } else {
            // Migrate old asset_info to new asset_infos
            asset_infos.insert(
                "Windows".to_string(),
                GameAsset::from_json(
                    value
                        .get("asset_info")
                        .unwrap_or(&serde_json::Value::Object(serde_json::Map::new())),
                ),
            );
        }
        let sidecar = value
            .get("sidecar")
            .filter(|v| !v.is_null())
            .map(Sidecar::from_json);
        let achievements = value
            .get("achievements")
            .filter(|v| !v.is_null())
            .map(Achievements::from_json);
        let base_urls = str_array(value, "base_urls");
        Self {
            app_name: as_str(value, "app_name"),
            app_title: as_str(value, "app_title"),
            metadata,
            asset_infos,
            base_urls,
            sidecar,
            achievements,
        }
    }
}

/// Local metadata for an installed app.
/// Persisted as JSON by lfs/lgndry; field names match the Python JSON keys
/// exactly for compatibility.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledGame {
    pub app_name: String,
    pub install_path: String,
    pub title: String,
    pub version: String,
    pub base_urls: Vec<String>,
    pub can_run_offline: bool,
    pub egl_guid: String,
    pub executable: String,
    pub install_size: i64,
    pub install_tags: Vec<String>,
    pub is_dlc: bool,
    pub launch_parameters: String,
    pub manifest_path: String,
    pub needs_verification: bool,
    pub platform: String,
    pub prereq_info: Option<serde_json::Value>,
    pub uninstaller: Option<serde_json::Value>,
    pub requires_ot: bool,
    pub save_path: Option<String>,
    pub is_preloaded: bool,
}

impl InstalledGame {
    pub fn from_json(value: &serde_json::Value) -> Self {
        Self {
            app_name: as_str(value, "app_name"),
            install_path: as_str(value, "install_path"),
            title: as_str(value, "title"),
            version: as_str(value, "version"),
            base_urls: str_array(value, "base_urls"),
            can_run_offline: bool_true(value, "can_run_offline"),
            egl_guid: as_str(value, "egl_guid"),
            executable: as_str(value, "executable"),
            install_size: value.get("install_size").and_then(|v| v.as_i64()).unwrap_or(0),
            install_tags: str_array(value, "install_tags"),
            is_dlc: bool_true(value, "is_dlc"),
            launch_parameters: as_str(value, "launch_parameters"),
            manifest_path: as_str(value, "manifest_path"),
            needs_verification: bool_true(value, "needs_verification"),
            platform: value.get("platform").and_then(|v| v.as_str()).unwrap_or("Windows").to_string(),
            prereq_info: value.get("prereq_info").cloned(),
            uninstaller: value.get("uninstaller").cloned(),
            requires_ot: bool_true(value, "requires_ot"),
            save_path: value.get("save_path").and_then(|v| v.as_str()).map(|s| s.to_string()),
            is_preloaded: bool_true(value, "is_preloaded"),
        }
    }
}

/// Metadata for a cloud save manifest.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveGameFile {
    pub app_name: String,
    pub filename: String,
    pub manifest_name: String,
    pub datetime: Option<chrono::DateTime<chrono::Utc>>,
}

/// Save-game age comparison.
/// Python enum values: LOCAL_NEWER = 0, REMOTE_NEWER = 1, SAME_AGE = 2,
/// NO_SAVE = 3. Serde serializes these as variant names (strings); use
/// status as i32 for the numeric value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SaveGameStatus {
    LocalNewer = 0,
    RemoteNewer = 1,
    SameAge = 2,
    NoSave = 3,
}

/// File verification result.
/// Python enum values: HASH_MATCH = 0, HASH_MISMATCH = 1, FILE_MISSING = 2,
/// OTHER_ERROR = 3. Serde serializes these as variant names (strings); use
/// result as i32 for the numeric value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum VerifyResult {
    HashMatch = 0,
    HashMismatch = 1,
    FileMissing = 2,
    OtherError = 3,
}

/// Parameters for launching a game.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaunchParameters {
    // game-supplied parameters
    pub game_parameters: Vec<serde_json::Value>,
    pub game_executable: String,
    pub game_directory: String,
    // EGL parameters (auth, ovt, etc.)
    pub egl_parameters: Vec<serde_json::Value>,
    // command line before executable (WINE, gamemode, etc.)
    pub launch_command: Vec<serde_json::Value>,
    // working directory for launched process
    pub working_directory: String,
    // user and environment supplied options
    pub user_parameters: Vec<serde_json::Value>,
    pub environment: serde_json::Value,
    pub pre_launch_command: String,
    pub pre_launch_wait: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The compact raw store must serialize back exactly like the original
    /// `serde_json::Value` in both compact and pretty modes (including nested
    /// objects, numbers, escapes, and non-ASCII strings).
    #[test]
    fn raw_json_serialization_matches_value() {
        let source = r#"{
            "z": [1, 2.5, -0.0, 1e300, true, null],
            "a": {"b": "quote \" slash \\ newline \n unicode \u00e9", "arr": [{"x": 1}, {"x": 2}]},
            "empty_obj": {},
            "empty_arr": []
        }"#;
        let value: serde_json::Value = serde_json::from_str(source).unwrap();
        let wrapped = RawJson::from_value(&value);
        assert_eq!(wrapped.raw(), serde_json::to_string(&value).unwrap());
        assert_eq!(
            serde_json::to_string(&wrapped).unwrap(),
            serde_json::to_string(&value).unwrap()
        );
        assert_eq!(
            serde_json::to_string_pretty(&wrapped).unwrap(),
            serde_json::to_string_pretty(&value).unwrap()
        );
        assert_eq!(wrapped.value(), value);
    }

    /// Game metadata and achievement definitions are stored as compact JSON
    /// but must deserialize/serialize to the same values as before and still
    /// drive the metadata accessors.
    #[test]
    fn game_metadata_and_achievements_roundtrip() {
        let stored = json!({
            "app_name": "Test",
            "app_title": "Test Game",
            "metadata": {
                "namespace": "ns",
                "id": "cat",
                "customAttributes": {
                    "FolderName": {"value": "TestFolder"},
                    "SafeToRunOffline": {"value": "true"}
                },
                "categories": [{"path": "addons/launchable"}],
                "nested": {
                    "z": [1, 2, {"k": "quote \" slash \\ unicode \u{00e9}"}],
                    "a": null
                }
            },
            "achievements": {
                "namespace": "ns",
                "total_achievements": 2,
                "total_product_xp": 100,
                "achievement_sets": [{"id": "set"}],
                "platinum_rarity": {"percent": 1.5},
                "achievements": [
                    {"achievement": {"name": "Ach 1"}, "rarity": {"percent": 12.5}},
                    {"achievement": {"name": "Ach 2 \"q\""}, "rarity": {"percent": 0.1}}
                ]
            }
        });
        let game = Game::from_json(&stored);
        let meta_value = stored["metadata"].clone();
        let ach_value = stored["achievements"]["achievements"].clone();

        assert_eq!(game.metadata.value(), meta_value);
        assert_eq!(
            game.metadata.raw(),
            serde_json::to_string(&meta_value).unwrap()
        );
        assert_eq!(
            serde_json::to_string(&game.metadata).unwrap(),
            serde_json::to_string(&meta_value).unwrap()
        );
        assert_eq!(
            serde_json::to_string_pretty(&game.metadata).unwrap(),
            serde_json::to_string_pretty(&meta_value).unwrap()
        );

        let achievements = game.achievements.as_ref().expect("achievements");
        assert_eq!(achievements.achievements.value(), ach_value);
        assert_eq!(
            achievements.achievements.raw(),
            serde_json::to_string(&ach_value).unwrap()
        );
        assert_eq!(
            serde_json::to_string_pretty(&achievements.achievements).unwrap(),
            serde_json::to_string_pretty(&ach_value).unwrap()
        );

        let game_value = serde_json::to_value(&game).unwrap();
        assert_eq!(game_value["metadata"], meta_value);
        assert_eq!(
            game_value["achievements"]["achievements"],
            ach_value
        );
        assert_eq!(game.catalog_item_id().as_deref(), Some("cat"));
        assert_eq!(game.namespace().as_deref(), Some("ns"));
        assert!(game.is_launchable_addon());
        assert!(!game.is_dlc());

        // Missing metadata keeps the old default `{}` and empty achievement
        // definitions keep the old default `[]`.
        let minimal = Game::from_json(&json!({"app_name": "Minimal", "app_title": "Minimal"}));
        assert_eq!(minimal.metadata.raw(), "{}");
        assert_eq!(minimal.metadata.value(), json!({}));
        assert!(minimal.achievements.is_none());
    }
}
