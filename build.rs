//! Embed the in-process helper DLL produced by the `omnimizo-helper` workspace member.
//!
//! Cargo does not guarantee build order between workspace packages, so CI builds the helper
//! before compiling the app. This script copies the DLL (when present) to `OUT_DIR` where the
//! app embeds it, and always writes a placeholder file so the app compiles without it. When
//! the helper is missing the app reports it as not embedded instead of failing the build.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=OMNIMIZO_HELPER_DLL");

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set by Cargo"));
    let dest = out_dir.join("omnimizo_helper.dll");
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();

    if target_os != "windows" {
        fs::write(&dest, b"").expect("write placeholder helper for non-Windows target");
        return;
    }

    // OUT_DIR is target/<profile>/build/<package>-<hash>/out.
    let profile_dir = Path::new(&out_dir)
        .ancestors()
        .nth(3)
        .map(Path::to_path_buf);
    let mut candidates = Vec::new();
    if let Some(explicit) = env::var_os("OMNIMIZO_HELPER_DLL") {
        candidates.push(PathBuf::from(explicit));
    }
    if let Some(profile_dir) = &profile_dir {
        candidates.push(profile_dir.join("omnimizo_helper.dll"));
        candidates.push(profile_dir.join("deps").join("omnimizo_helper.dll"));
        if let Some(target_dir) = profile_dir.parent() {
            candidates.push(target_dir.join("release").join("omnimizo_helper.dll"));
        }
    }

    for candidate in &candidates {
        println!("cargo:rerun-if-changed={}", candidate.display());
    }

    if let Some(found) = candidates.iter().find(|path| path.is_file()) {
        let bytes = fs::read(found).unwrap_or_else(|error| {
            panic!("failed to read helper DLL {}: {error}", found.display())
        });
        fs::write(&dest, bytes).expect("write embedded helper DLL");
        println!(
            "cargo:warning=embedded Omnimizo helper DLL from {}",
            found.display()
        );
    } else {
        fs::write(&dest, b"").expect("write empty helper placeholder");
        println!(
            "cargo:warning=omnimizo_helper.dll was not found; building without the embedded helper"
        );
    }
}
