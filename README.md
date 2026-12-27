# Omnimizo

Omnimizo is an independent native Windows 11 customization app written in Rust. It targets
the real Windows taskbar and shell UI; it does not ship a third-party plugin runtime or a
replacement taskbar.

> Status: Phase 2 interface and theme engine. Shell modifications are not implemented yet, and
> every catalogued feature is reported as unavailable until a real backend exists.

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

- `src/app.rs` — application orchestration, theme sync, debounced autosave, shutdown restore
- `src/theme.rs` — dark and light palettes, accent presets, egui style application
- `src/ui/` — sidebar, dashboard, search, favorites, feature detail, settings, diagnostics
- `src/runtime/` — per-user paths, local rolling logs, single-instance mutex
- `src/platform/` — Windows build detection, compatibility classification, native dialogs
- `src/config/` — versioned JSON schema, migrations, atomic store, recovery, import/export
- `src/features/` — feature catalog, registry, lifecycle contract, runtime states
- `src/error.rs` — application and configuration errors
- `.github/workflows/ci.yml` — Windows CI and artifact upload
- `docs/superpowers/specs/` — approved design
- `docs/superpowers/plans/` — implementation plans

## Phase 1 foundation

- First run creates `%APPDATA%\Omnimizo\config.json`; logs are written under
  `%LOCALAPPDATA%\Omnimizo\logs`.
- Configuration is validated and migrated on load. Corrupt files are quarantined and
  recovered from the last valid backup, or reset to defaults if no valid backup exists.
  Unsupported features can never be enabled by an edited config file.
- Windows 11 24H2 (26100) and 25H2 (26200) are the tested baselines; newer builds start
  with a "feature checks required" note, and older builds or non-x64 targets are reported
  as unsupported.
- The catalog is in place and every feature is honestly shown as unavailable until its
  native backend is implemented.

## Phase 2 interface and theme engine

- The window uses a sidebar workspace: dashboard with availability stats and categories,
  favorites, category pages with responsive feature cards, feature details, settings, and
  system diagnostics.
- Dark, light, and follow-system themes share one palette built around the coral accent
  (`#F08070`), with accent presets, a custom sRGB picker, and a reset-to-defaults control.
  Appearance is applied immediately without restarting.
- Feature cards always show availability, runtime state, and the reason a control is
  disabled. The detail page includes a clearly labelled illustrative preview (never a fake
  live preview), restoration capability, and technical details. Unsupported features cannot
  be toggled.
- Configuration schema version 2 stores appearance preferences and favorites alongside
  feature state. Version 0 and 1 files migrate automatically on load and import.
- Edits autosave after a short debounce; the sidebar shows save status and a retry control
  when a write fails. Changes are also flushed on exit before features are restored.
- Settings can copy the configuration as JSON, show it in the import box, export to a file
  path, or import from a file or pasted JSON. Imports are validated and migrated; unsupported
  enabled features are turned off and reported.
- System diagnostics shows compatibility, schema version, configuration health, startup
  warnings, feature counts, and any currently applied or errored features.

## Roadmap

- Phase 1: foundation, configuration, feature registry, CI
- Phase 2: full interface and theme engine
- Phase 3: native taskbar appearance engine
- Phases 4–8: native shell features, helper infrastructure, recovery, packaging

See `docs/superpowers/specs/2026-12-27-omnimizo-design.md` for the design and feasibility
policy. Features that cannot be implemented natively and reversibly are marked Unsupported
with a reason instead of being simulated.
