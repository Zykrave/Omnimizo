//! Runtime support: paths, logging, and the single-instance guard.

pub mod instance;
pub mod logging;
pub mod paths;

pub use instance::{APPLICATION_INSTANCE_NAME, InstanceError, SingleInstance};
pub use logging::{LogGuard, init as init_logging, install_panic_hook, show_fatal_error};
pub use paths::AppPaths;
