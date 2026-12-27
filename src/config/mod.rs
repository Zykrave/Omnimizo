//! Versioned configuration, persistence, recovery, and schema helpers.

pub mod schema;
pub mod store;

pub use schema::{
    AppConfig, CURRENT_SCHEMA_VERSION, StoredFeatureConfig, from_value, to_json_string, validate,
};
pub use store::{ConfigStore, LoadOutcome, LoadStatus, backup_path_for};
