//! Omnimizo: native Windows 11 taskbar and shell customization.

#![deny(unsafe_code)]

pub mod app;
pub mod config;
pub mod error;
pub mod features;
pub mod platform;
pub mod runtime;

pub use app::run;
pub use error::{ConfigError, OmnimizoError};
