//! Omnimizo: native Windows 11 taskbar and shell customization.

#![deny(unsafe_code)]

pub mod app;
pub mod config;
pub mod error;
pub mod features;
pub mod platform;
pub mod profiles;
pub mod runtime;
pub mod theme;
pub mod ui;

pub use app::run;
pub use error::{ConfigError, OmnimizoError};
