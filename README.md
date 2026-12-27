# Omnimizo

Omnimizo is an independent native Windows 11 customization app written in Rust. It targets
the real Windows taskbar and shell UI; it does not ship a third-party plugin runtime or a
replacement taskbar.

> Status: Phase 1 foundation. Shell modifications are not implemented yet, and every
> catalogued feature is reported as unavailable until a real backend exists.

## Tech stack

- Rust (stable, pinned in `rust-toolchain.toml`) and Cargo
- `egui` / `eframe` desktop UI
- `windows` crate for isolated Windows API integration
- Versioned JSON configuration

## Builds happen in GitHub Actions

No local Rust build is required. Every push runs `.github/workflows/ci.yml` on a Windows
runner, which performs:

1. `cargo fmt --all -- --check`
2. `cargo clippy --workspace --all-targets --locked -- -D warnings`
3. `cargo test --workspace --locked`
4. `cargo build --release --locked`
5. Uploads the portable artifact `omnimizo-windows-x64` from the workflow run.

The same commands can be run locally by contributors who want to build on their machine.
The signed-in maintainer workflow for Omnimizo uses CI as the build and test runner.

## Repository layout

- `src/app.rs` — eframe application and UI entry point
- `.github/workflows/ci.yml` — Windows CI and artifact upload
- `docs/superpowers/specs/` — approved design
- `docs/superpowers/plans/` — implementation plans

## Roadmap

- Phase 1: foundation, configuration, feature registry, CI
- Phase 2: full interface and theme engine
- Phase 3: native taskbar appearance engine
- Phases 4–8: native shell features, helper infrastructure, recovery, packaging

See `docs/superpowers/specs/2026-12-27-omnimizo-design.md` for the design and feasibility
policy. Features that cannot be implemented natively and reversibly are marked Unsupported
with a reason instead of being simulated.
