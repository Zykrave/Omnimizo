# Omnimizo Design

Date: 2026-12-27
Status: approved in conversation; Phase 1 is the current implementation target

## Intent

Omnimizo is an independent, native Windows 11 customization app written in Rust. It restores
the kind of taskbar customization people expect from TranslucentTB and selected Windhawk
mods, without depending on either runtime. All features are built-in modules shipped in this
repository.

The app must modify the real Windows taskbar and shell UI. It must never present an
Omnimizo-owned replacement taskbar or an unbacked toggle as a working native modification.

## Goals and non-goals

Goals:

- Native Windows 11 x64 desktop app using `egui`/`eframe`, built by GitHub Actions.
- Trustworthy feature registry: every advertised feature is Supported, Experimental, or
  Unsupported with a reason.
- Reversible modifications with compatibility checks, persistence, logging, and recovery.
- Per-user operation without administrator rights for normal use.
- Single primary executable and offline use except optional update checks.

Non-goals:

- A third-party plugin runtime or loading third-party mods.
- Replacing the Windows taskbar with a custom dock.
- Silently installing updates.
- Telemetry.
- Claiming features work before they have been run on a real Windows 11 desktop.

## Shell integration approach

Two mechanisms, introduced in order of risk:

1. **Out-of-process shell window integration (TranslucentTB-style).** Phase 3 and later
   appearance work changes the native taskbar windows from the Omnimizo process using
   documented APIs where available and narrowly isolated, clearly documented shell
   techniques where not. No code runs inside Windows processes.
2. **Own in-process helper (Windhawk-style).** Deeper native UI changes that cannot be made
   from outside Explorer need Omnimizo's own helper DLL loaded into the relevant Windows
   process. It is built from this repository, embedded in the main executable, and never
   replaces a Windows component permanently. These features are opt-in Experimental,
   compatibility-gated by Windows build, and restored on disable, failure, and shutdown.
   Injecting into shell processes can trigger antivirus heuristics, especially when
   unsigned; code signing is part of release readiness.

If a feature cannot be implemented natively and reversibly under these rules, its
availability is `Unsupported` with an explanation. A separate overlay or dock is never
substituted for the native taskbar.

## Architecture

- `omnimizo` library plus one binary entry point. UI, state, and Windows code stay separate.
- Future `crates/omnimizo-helper` cdylib workspace member for the in-process helper (Phase 4+),
  embedded as a binary resource in the app. One distributed executable.
- Modules:
  - `app` — application state and orchestration; no Win32 calls.
  - `config` — versioned JSON schema, typed settings codecs, validation, atomic store,
    backup/recovery, migrations.
  - `features` — registry, availability, lifecycle trait, catalog, settings codecs.
  - `platform` — Windows build/architecture detection and (later) native adapters. Unsafe
    FFI is isolated here with documented safety invariants.
  - `runtime` — paths, logging, single-instance guard, lifecycle events.
  - `ui` — Phase 2 full interface. Phase 1 only a minimal status window.
  - `theme` — Phase 2 design tokens.
  - Future modules: `tray`, `profiles`, `recovery`, `updates`.
- No unnecessary global mutable state. Platform capabilities are passed explicitly.

## Feature model

Each feature has metadata: stable ID, display name, description, category, support level
(Supported / Experimental / Unsupported with reason), restoration capability, default
settings, and controls. Runtime state is Disabled, Enabled, or Error. Unsupported features
cannot be enabled. UI state is derived from the registry.

Lifecycle operations are `probe`, `enable`, `apply`, `update`, `disable`, and `restore`.
The registry validates settings before enabling, only commits new state after an operation
succeeds, rolls back to the previous settings when an update fails, attempts restore on
disable failure, and records errors for the UI and logs. Failed enable/apply never leaves a
feature marked Enabled. Unsupported features never touch Windows.

## Configuration

Location: `%APPDATA%\Omnimizo\config.json`; backup `config.backup.json`. Logs live under
`%LOCALAPPDATA%\Omnimizo\logs`.

```json
{
  "schema_version": 1,
  "features": {
    "taskbar.appearance": {
      "enabled": true,
      "settings": { }
    }
  }
}
```

- Unknown feature IDs are preserved when saving so downgrading does not silently delete
  data.
- Each registered feature owns a typed settings struct; the persisted form is JSON validated
  by the feature's codec. Unsupported features cannot be enabled.
- Writes use a temporary file in the same directory, flush, and atomic replace. The last
  valid primary file is kept as backup.
- On load: migrate, validate, repair from backup if needed, otherwise quarantine the bad
  primary and use defaults. Invalid feature settings fall back individually and are logged.
- Autosave debouncing is added with the Phase 2 settings UI.

## Compatibility and recovery

Windows 11 24H2 (build 26100) and 25H2 (build 26200) are supported baselines. Newer builds
are accepted only as "newer, feature checks required"; each feature performs its own build
probe. Non-Windows builds compile for tests where possible but shell features are
Unsupported.

Single instance uses a per-session named mutex via Win32. Normal startup applies eligible
enabled features unless Safe mode is active or crash recovery has disabled them. Phase 7
adds the recovery journal, tray, startup registration, and update checks.

## Visual direction (Phase 2)

Dark default tokens: background `#17171C`, sidebar `#202027`, card `#26262F`, elevated
`#30303A`, primary text `#F1F0F4`, secondary `#A9A7B3`, accent `#F08070`, border `#3C3B46`.
Light, dark, and follow-system themes; accent customisation; rounded cards; compact
Fluent/Material-inspired layout; coral switches; responsive 3/2/1-column grid. Fallback
painted surfaces are used where native Mica/Acrylic backdrop is unavailable, and this is
documented in the UI.

## Roadmap

- Phase 1 (v0.1 foundation): Cargo project, CI, config, feature registry, compatibility,
  logging, single instance, minimal window, tests.
- Phase 2 (v0.1 UI): full theme engine, sidebar, dashboard, cards, settings pages, preview,
  search, favorites, import/export.
- Phase 3 (v0.2): out-of-process native taskbar appearance engine with presets.
- Phase 4 (v0.3): native taskbar behavior plus the own helper infrastructure.
- Phase 5 (v0.4): Start menu and Explorer features with feasibility gates.
- Phase 6 (v0.5): shell/notification features and profile engine.
- Phase 7 (v0.6): tray, startup, safe mode, recovery journal, update checks.
- Phase 8 (v0.9–v1.0): MSI/MSIX packaging, signing docs, release workflow.

Each phase is compiled, tested, and pushed before the next begins. Shell features that
cannot be built natively, reversibly, and without unacceptable risk stay Unsupported with a
reason.
