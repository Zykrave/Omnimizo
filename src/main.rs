//! Omnimizo application entry point.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if let Err(error) = omnimizo::run() {
        omnimizo::runtime::show_fatal_error(&error.to_string());
        std::process::exit(1);
    }
}
