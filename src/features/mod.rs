//! Feature catalog, registry, lifecycle contract, and settings boundaries.

pub mod builtin;
pub mod catalog;
pub mod lifecycle;
pub mod registry;

pub use catalog::planned_features;
pub use lifecycle::{
    Availability, Category, FeatureError, FeatureHost, FeatureId, FeatureMetadata, FeaturePreset,
    FeatureRuntime, FeatureState, Restoration, RuntimeFailure,
};
pub use registry::{FeatureEntry, FeatureIssue, FeatureRegistry};
