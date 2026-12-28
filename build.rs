//! Embed the in-process helper DLL produced by the `omnimizo-helper` workspace member.
//!
//! Cargo does not guarantee build order between workspace packages, so CI builds the helper
//! before compiling the app. This script copies the DLL (when present) to `OUT_DIR` where the
//! app embeds it, and always writes a placeholder file so the app compiles without it. When
//! the helper is missing the app reports it as not embedded instead of failing the build.
//!
//! The DLL is located from `OMNIMIZO_HELPER_DLL` when set, otherwise from the workspace
//! target directory derived from `CARGO_TARGET_DIR` / `CARGO_MANIFEST_DIR` and the profile
//! folders beside `OUT_DIR`.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn helper_file_name() -> String {
    "omnimizo_helper.dll".to_owned()
}

fn push_candidate(candidates: &mut Vec<PathBuf>, path: PathBuf) {
    if !candidates.contains(&path) {
        candidates.push(path);
    }
}

fn collect_candidates(out_dir: &Path) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(explicit) = env::var_os("OMNIMIZO_HELPER_DLL") {
        push_candidate(&mut candidates, PathBuf::from(explicit));
    }

    let name = helper_file_name();
    let profile = env::var("PROFILE").unwrap_or_else(|_| "debug".into());
    let manifest_dir = env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from);
    let target_dir = env::var_os("CARGO_TARGET_DIR")
        .map(|dir| Path::new(&dir).to_path_buf())
        .or_else(|| manifest_dir.as_ref().map(|dir| dir.join("target")));

    if let Some(target_dir) = &target_dir {
        for profile_name in [profile.as_str(), "debug", "release"] {
            push_candidate(&mut candidates, target_dir.join(profile_name).join(&name));
            push_candidate(
                &mut candidates,
                target_dir.join(profile_name).join("deps").join(&name),
            );
        }
    }

    // OUT_DIR is <target>/<profile>/build/<package>-<hash>/out. Check each ancestor for the
    // helper output and for profile folders beside it so a non-default layout still resolves.
    for ancestor in out_dir.ancestors().take(6) {
        push_candidate(&mut candidates, ancestor.join(&name));
        push_candidate(&mut candidates, ancestor.join("deps").join(&name));
        push_candidate(&mut candidates, ancestor.join("debug").join(&name));
        push_candidate(&mut candidates, ancestor.join("release").join(&name));
    }

    candidates
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=OMNIMIZO_HELPER_DLL");

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set by Cargo"));
    let dest = out_dir.join(helper_file_name());
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();

    if target_os != "windows" {
        fs::write(&dest, b"").expect("write placeholder helper for non-Windows target");
        return;
    }

    let candidates = collect_candidates(&out_dir);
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
            "cargo:warning=omnimizo_helper.dll was not found (OUT_DIR={}, checked {candidates:#?}); building without the embedded helper",
            out_dir.display()
        );
    }
}
