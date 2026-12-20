//! The public seam between the Community edition and the official Noah build.
//!
//! The Community edition depends only on this crate. The official build
//! implements [`Edition`] privately and calls `noah_app::run` with it.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Names of the paid features that the official build can offer. The public
/// core never implements them; it only reports which ones an edition claims to
/// support.
pub const PRO_FEATURES: &[&str] = &[
    "backups",
    "bootstrap",
    "alerts",
    "sync",
    "roles",
    "audit-log",
    "shared-templates",
];

/// The features an edition advertises. A feature is shown only when it is in
/// this set; an unbuilt feature gets no UI at all.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FeatureSet(pub Vec<String>);

impl FeatureSet {
    pub fn from_names(names: &[&str]) -> Self {
        Self(names.iter().map(|name| name.to_string()).collect())
    }

    /// Every paid feature: what the official single binary contains.
    pub fn all_pro() -> Self {
        Self::from_names(PRO_FEATURES)
    }

    pub fn contains(&self, feature: &str) -> bool {
        self.0.iter().any(|name| name == feature)
    }

    pub fn names(&self) -> &[String] {
        &self.0
    }
}

/// Runtime context passed to [`Edition::on_start`].
#[derive(Debug, Clone)]
pub struct AppContext {
    pub app_data_dir: PathBuf,
    /// Derived machine id, never the raw platform identifier.
    pub mid: String,
    /// True when the installation had to fall back to a local install id.
    pub weak_machine: bool,
    pub app_version: String,
}

/// What `get_edition` returns to the frontend.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditionInfo {
    pub name: &'static str,
    pub features: Vec<String>,
    pub can_activate: bool,
}

/// Network actions that only the official build implements. The Community
/// edition returns `None` from [`Edition::license_actions`].
#[async_trait]
pub trait LicenseActions: Send + Sync {
    /// Exchange a licence key for a signed, machine-bound token.
    async fn activate(
        &self,
        key: &str,
        mid: &str,
        app_version: &str,
        label: Option<&str>,
    ) -> Result<String, String>;
    /// Ask the server for a fresh token for an existing token.
    async fn refresh(&self, token: &str, mid: &str, app_version: &str) -> Result<String, String>;
    /// Release this machine's activation on the server.
    async fn deactivate(&self, token: &str, mid: &str) -> Result<(), String>;
}

/// An edition of Noah. Implemented publicly by [`CommunityEdition`] and
/// privately by the official build.
#[async_trait]
pub trait Edition: Send + Sync {
    fn name(&self) -> &'static str;
    fn features(&self) -> FeatureSet;

    /// Tauri cannot compose two `invoke_handler` closures, so the app always
    /// registers one generic `edition_invoke` command that dispatches here.
    /// Editions may still add managed state or plugins in this hook.
    fn register_commands(&self, builder: tauri::Builder<tauri::Wry>) -> tauri::Builder<tauri::Wry> {
        builder
    }

    fn on_start(&self, ctx: &AppContext);

    fn license_actions(&self) -> Option<Box<dyn LicenseActions>>;

    fn can_activate(&self) -> bool {
        self.license_actions().is_some()
    }

    /// Dispatch an edition-specific frontend command.
    async fn invoke(
        &self,
        _command: &str,
        _args: serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        Err("this edition has no extra commands".to_string())
    }
}

/// The Community edition: everything in this repository, no paid features and
/// no activation client.
#[derive(Debug, Default)]
pub struct CommunityEdition;

impl Edition for CommunityEdition {
    fn name(&self) -> &'static str {
        "community"
    }

    fn features(&self) -> FeatureSet {
        FeatureSet::default()
    }

    fn on_start(&self, _ctx: &AppContext) {}

    fn license_actions(&self) -> Option<Box<dyn LicenseActions>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn community_has_no_pro_features_or_activation() {
        let edition = CommunityEdition;
        assert_eq!(edition.name(), "community");
        assert!(edition.features().names().is_empty());
        assert!(!edition.can_activate());
    }

    #[test]
    fn pro_feature_set_contains_every_named_feature() {
        let features = FeatureSet::all_pro();
        for name in PRO_FEATURES {
            assert!(features.contains(name));
        }
        assert!(!features.contains("unknown"));
    }
}
