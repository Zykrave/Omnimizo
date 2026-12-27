//! Versioned configuration, persistence, recovery, and schema helpers.

pub mod schema;
pub mod store;

pub use schema::{
    AppConfig, CURRENT_SCHEMA_VERSION, StoredFeatureConfig, ThemeMode, UiConfig, from_value,
    to_json_string, validate,
};
pub use store::{
    ConfigStore, LoadOutcome, LoadStatus, backup_path_for, export_to_path, import_from_path,
    parse_import,
};
