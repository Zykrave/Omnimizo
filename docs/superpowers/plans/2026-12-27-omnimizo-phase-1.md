# Omnimizo Phase 1 Foundation Implementation Plan

> **For agentic workers:** Execute this plan task-by-task. Steps use checkbox (`- [ ]`) syntax. Remote GitHub Actions is the only build/test runner by explicit user request; no local Cargo builds or tests are run.

**Goal:** A compilable, testable Omnimizo foundation that launches an egui status window and is built by GitHub Actions on Windows x64.

**Architecture:** A library crate holds config, feature registry/lifecycle, runtime helpers, and platform detection; a thin `main.rs` starts logging, takes the single-instance guard, loads config, and runs eframe. GitHub Actions compiles, lints, tests, and uploads the release executable.

**Tech Stack:** Rust 1.101.0 (edition 2024), eframe/egui 0.38.1, windows 0.101.0, serde/serde_json, tracing, thiserror.

**Spec:** `docs/superpowers/specs/2026-12-27-omnimizo-design.md`

## Global Constraints

- Windows 11 x64 target; no administrator requirement for normal operation.
- No local builds or tests; GitHub Actions (`windows-latest`) is the sole build/test runner.
- No telemetry, no hardcoded personal paths, no third-party runtime, no placeholder presented as complete.
- Unsafe code only in `src/platform` and `src/runtime/instance.rs`, each block with a safety comment.
- Cargo dependencies pinned in `Cargo.lock`; no extra direct dependencies without need.
- Shell modifications are out of scope for Phase 1; every catalog feature is Unsupported until a real backend exists.

## Review Focus

- Corrupt or hand-edited config files: must recover without crashing, lose the backup, or silently enable unsupported features.
- Unsupported features: enabling must be rejected; loading a config cannot mark them enabled.
- Windows builds below 24H2, unknown newer builds, and non-Windows CI: compatibility must say unsupported rather than guess.
- Shutdown/disable failures: state must not claim a feature is cleanly disabled when restoration failed.
- Paths containing spaces/non-ASCII characters and first run with no directories: must work without panics.

---

### Task 1: Repository skeleton, CI, and minimal window

**Files:** `Cargo.toml`, `rust-toolchain.toml`, `.gitignore`, `README.md`, `.github/workflows/ci.yml`, `src/main.rs`, `src/lib.rs`, `src/app.rs`.

**Interfaces:** Produces `omnimizo::run() -> Result<(), OmnimizoError>`; binary calls it.

- [ ] Write the toolchain pin, Cargo manifest, ignore rules, README, and CI workflow (fmt, clippy `-D warnings`, test, release build, artifact upload; push/PR/manual dispatch).
- [ ] Add minimal `eframe` window titled "Omnimizo" showing name/version text.
- [ ] Commit, push, and confirm Actions compiles and uploads the artifact.

### Task 2: Paths, logging, single instance, Windows detection

**Files:** `src/error.rs`, `src/runtime/{mod.rs,paths.rs,logging.rs,instance.rs}`, `src/platform/{mod.rs,compatibility.rs}`, tests in modules.

**Interfaces:** Produces `AppPaths::discover()`, `init_logging(&AppPaths) -> Result<LogGuard, OmnimizoError>`, `SingleInstance::acquire(name) -> Result<Self, AlreadyRunning>`, `detect_compatibility() -> CompatibilityReport`.

- [ ] Add tests for build classification (`22631` unsupported, `26100`/`26200` supported, `27000` supported-with-caveat), path layout, and mutex second-acquire failure (Windows-only).
- [ ] Push and verify failures in CI (missing implementation).
- [ ] Implement the modules with Win32 calls isolated and documented.
- [ ] Push and verify all tests pass and clippy is clean.

### Task 3: Versioned config store with atomic writes and recovery

**Files:** `src/config/{mod.rs,schema.rs,store.rs}` plus unit tests.

**Interfaces:** Produces `AppConfig`, `StoredFeatureConfig`, `ConfigStore::new(path)`, `load() -> LoadOutcome`, `save(&AppConfig) -> Result<()>`.

- [ ] Add tests: missing file yields defaults; malformed primary + valid backup loads backup; malformed primary and backup quarantines primary and yields defaults; JSON round-trip; unknown feature IDs preserved; unsupported feature stays disabled; backup is previous valid primary; atomic save leaves no temp file.
- [ ] Push tests first (RED), then implement (GREEN) and verify on CI.

### Task 4: Feature registry and lifecycle

**Files:** `src/features/{mod.rs,registry.rs,lifecycle.rs,settings.rs,catalog.rs}` plus tests.

**Interfaces:** Produces `FeatureId`, `Category`, `Availability`, `Restoration`, `FeatureMetadata`, `FeatureState`, `FeatureError`, `FeatureHost`, `FeatureRuntime` trait, `FeatureRegistry::{with_catalog, register, get, get_mut, iter, apply_config, set_enabled, update_settings, restore_all, enabled_count, len}`, catalog of planned features.

- [ ] Add tests with an in-memory fake runtime: unsupported enable rejected; successful enable transitions state; failing enable does not mark enabled; failed update rolls back settings; failed disable becomes Error; successful restore returns Disabled; persisted config cannot enable unsupported features; catalog IDs are unique and valid.
- [ ] Push RED, implement, push GREEN.

### Task 5: Application wiring and status window

**Files:** `src/app.rs`, `src/main.rs`, `README.md`.

**Interfaces:** App loads config, constructs registry with catalog, applies config states, renders status (version, OS build, compatibility, config path, feature counts), restores on exit; panic/error paths log locally.

- [ ] Implement wiring; ensure clippy is clean and tests still pass in CI.
- [ ] Verify the release artifact downloads and launches (manual user check).

## Verification

Remote CI must show green for: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace --locked`, `cargo build --release --locked`, artifact `omnimizo-windows-x64` uploaded.
