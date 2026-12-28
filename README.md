# Omnimizo

Omnimizo is an independent native Windows 11 customization app written in Rust. It targets
the real Windows taskbar and shell UI; it does not ship a third-party plugin runtime or a
replacement taskbar.

> Status: v1.0.0 — Phases 1–8 complete (native backends remain honestly marked Experimental
> until verified on a real Windows 11 desktop). Ten features are backed by real engines: four
> taskbar appearance features that modify the real taskbar windows, three taskbar behavior
> features, and three Start menu / File Explorer settings that use documented per-user Windows
> registry values with capture and restore. Named feature-set profiles and general application
> preferences live in configuration schema version 4. Phase 7 adds the crash-recovery journal,
> `--safe-mode`, system tray icon, per-user startup registration, and read-only GitHub update
> checks; Phase 8 adds portable, per-user MSI (WiX v5), and MSIX packaging in CI and tagged
> releases. All other catalogued features remain honestly marked Unsupported with a reason.

## Tech stack

- Rust (stable, pinned in `rust-toolchain.toml`) and Cargo
- `egui` / `eframe` desktop UI
- `windows` crate for isolated Windows API integration
- Versioned JSON configuration

## Builds happen in GitHub Actions

No local Rust build is required. Every push runs `.github/workflows/ci.yml` on a Windows
runner, which performs:

1. `cargo fmt --all -- --check`
2. `cargo build --locked -p omnimizo-helper` (debug helper DLL embedded by `build.rs`)
3. `cargo clippy --workspace --all-targets --locked -- -D warnings`
4. `cargo test --workspace --locked`
5. `cargo build --release --locked -p omnimizo-helper`
6. `cargo build --release --locked`
7. Installs WiX Toolset v5 and runs `packaging/build-packages.ps1` to produce unsigned
   portable (`.zip`), per-user MSI (`.msi`), and MSIX (`.msix`) packages
8. Uploads `omnimizo-windows-x64` and `omnimizo-installers-windows-x64` from the workflow run.

Tagged releases (`v*`) run `.github/workflows/release.yml`, verify the tag matches
`Cargo.toml`, optionally sign artifacts when signing secrets are configured, generate
`SHA256SUMS.txt`, and publish a GitHub Release. See [docs/SIGNING.md](docs/SIGNING.md).

The same commands can be run locally by contributors who want to build on their machine.
The signed-in maintainer workflow for Omnimizo uses CI as the build and test runner.

For a local build, build the helper DLL first so `build.rs` can embed it:

```
cargo build --locked -p omnimizo-helper
cargo build --locked
```

If the helper DLL is missing, `build.rs` writes an empty placeholder so the app still
compiles; diagnostics then reports the helper as not embedded and helper-backed features stay
unavailable.

## Repository layout

- `src/app.rs` — application orchestration, theme sync, debounced autosave, shutdown restore
- `src/theme.rs` — dark and light palettes, accent presets, egui style application
- `src/ui/` — sidebar, dashboard, search, favorites, profiles, feature detail, settings,
  diagnostics
- `src/runtime/` — per-user paths, local rolling logs, single-instance mutex, crash-recovery
  journal (`recovery.rs`)
- `src/platform/` — Windows build detection, compatibility classification, native dialogs,
  the out-of-process taskbar appearance engine (`taskbar/`), the native taskbar behavior
  engine (`taskbar_behavior/`), the per-user Start menu and Explorer settings engine
  (`shell_settings/`), in-process helper management (`helper/`), per-user startup
  registration (`startup.rs`), notification-area tray icon (`tray.rs`), and WinHTTP update
  checker (`updater.rs`)
- `crates/omnimizo-helper/` — Omnimizo's own in-process helper DLL (ABI v1)
- `build.rs` — embeds the built helper DLL into the app without failing when it is absent
- `src/config/` — versioned JSON schema (v4), migrations, atomic store, recovery, import/export
- `src/features/` — feature catalog, registry, lifecycle contract, runtime states, built-in
  taskbar and shell-settings backends (`builtin.rs`)
- `src/profiles/` — saved feature-set snapshots: save, apply, delete, and restore-first switch
- `src/error.rs` — application and configuration errors
- `packaging/` — WiX v5 per-user MSI definition, MSIX manifest, and packaging script
- `.github/workflows/ci.yml` — Windows CI checks, build, and unsigned installer packaging
- `.github/workflows/release.yml` — tag-triggered release build, optional signing, checksums,
  and GitHub Release publishing
- `docs/SIGNING.md` — Authenticode signing, local MSIX sideloading, and release secret docs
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
- The catalog is in place. Features with a real backend are marked Experimental;
  everything else is honestly shown as unavailable with the reason.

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

## Phase 3 native taskbar appearance engine

Four features are backed by an out-of-process engine that acts only on native taskbar windows
(`Shell_TrayWnd` and `Shell_SecondaryTrayWnd`) reported by the shell:

- **Taskbar background** (`taskbar.appearance`): transparent, blur, acrylic, or solid accent
  policy with sRGB colour, opacity, and presets.
- **Floating taskbar** (`taskbar.floating`): an inset rounded window region scaled by each
  taskbar's DPI, with compact, floating, and pill presets.
- **Per-monitor taskbar** (`taskbar.per_monitor`): overrides keyed by monitor device name and
  a secondary-taskbar fallback, with presets.
- **Dynamic appearance** (`taskbar.dynamic`): overrides while a foreground window is
  maximized or the native Start menu is open, with presets.

The feature detail page exposes named preset buttons for each backend that are applied
through the same validated settings pipeline as stored configuration.

Resolution order per taskbar window is: named monitor override, secondary override
(non-primary taskbars), active dynamic condition (Start open before maximized), then the base
background. The engine caches the last applied accent and region per window and owner process,
polls every 500 ms while active to recover from Explorer restarts and monitor or condition
changes, and restores both the accent policy and window region when every component is
cleared or on exit.

These backends are **Experimental**: the accent call is an undocumented-by-contract user32
export resolved at runtime, and visual results can differ between shell builds. They are
compatibility-gated (the four features become unavailable with the compatibility reason when
the Windows check fails), require no administrator rights, avoid injecting code into Explorer,
and never substitute an Omnimizo-owned taskbar. Every remaining catalog feature stays
unavailable until its own real backend exists.

## Phase 4 native taskbar behavior and helper infrastructure

Three taskbar behavior features are backed by documented per-user Windows mechanisms:

- **Auto-hide** (`taskbar.auto_hide`): toggles the native taskbar auto-hide state through the
  shell appbar protocol (`SHAppBarMessage` with `ABM_GETSTATE`/`ABM_SETSTATE` on
  `Shell_TrayWnd`), capturing and restoring the exact original state flags.
- **Taskbar alignment** (`taskbar.alignment`): writes `TaskbarAl` (`0` left, `1` centre) under
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced`, restoring the previous
  value or deleting the value when it did not exist before.
- **Taskbar size** (`taskbar.size`): writes `TaskbarSi` (`0` small, `1` medium, `2` large) in
  the same key with the same capture/restore rules.

Each feature captures the original value on enable and restores it on disable, exit, and when
a feature is disabled due to a failed operation. Failed live updates roll back to the
previously applied value. The state machine is unit-tested against a fake backend that never
touches the real registry or taskbar. Alignment and size are applied by Explorer on its next
refresh or restart, which the catalog description states; auto-hide takes effect immediately.
All three require no administrator rights and are compatibility-gated as **Experimental** on
Windows 11 24H2+ x64. The remaining four behavior entries (`taskbar.magnification`,
`taskbar.hide_buttons`, `taskbar.scroll_volume`, `taskbar.context_menu`) stay **Unsupported**
with explicit reasons because they need in-process helper hooks that are not implemented yet.

Helper infrastructure is in place for those future features:

- `crates/omnimizo-helper` builds Omnimizo's own helper DLL (`omnimizo_helper.dll`) with no
  third-party dependencies. ABI v1 exports `DllMain`, `OmnimizoHelperAbiVersion`, and
  `OmnimizoHelperProbe` and does no work in `DllMain`.
- `build.rs` embeds the helper DLL from the build output (or `OMNIMIZO_HELPER_DLL`) and writes
  an empty placeholder when it is absent, so the app still compiles and reports the helper as
  not embedded.
- `HelperManager` stages the DLL under `%LOCALAPPDATA%\Omnimizo\helper`, injects it on demand
  with `LoadLibraryW` through a remote thread, verifies it by locating the loaded module and
  calling the exported probe, and unloads it with `FreeLibrary` on request and on shutdown.
  A pure-Rust PE export reader finds export addresses from the embedded image.
- The helper is never loaded automatically and no feature uses it yet. Diagnostics shows
  whether the build embeds the helper, its ABI version, and its size.

## Phase 5 Start menu and File Explorer feasibility gates

Three Start menu / File Explorer features are backed by per-user Windows registry values,
each captured before the first write and restored exactly (including deleting the value when it
did not exist before) on disable, failed operations, and exit:

- **Start menu transparency** (`start.transparency`): writes `EnableTransparency` under
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize`. This is the Windows
  transparency-effects switch that controls whether the native Start menu background is
  translucent; it affects other translucent Windows surfaces too.
- **Custom context menu appearance** (`explorer.context_menu_style`): writes
  `AppsUseLightTheme` under the same key (`0` dark, `1` light). Native Explorer context menus
  follow the Windows application theme, so this changes the app theme for all apps. The
  feature description states that explicitly.
- **Explorer spacing** (`explorer.spacing`): writes `UseCompactMode` under
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced` (`1` compact, `0`
  comfortable). Explorer windows may need a refresh to apply it.

Theme changes broadcast `WM_SETTINGCHANGE` with the `ImmersiveColorSet` area so the shell and
DWM reload personalisation values promptly; failure to send the notification is ignored because
the registry write already succeeded. The state machine is unit-tested against a fake backend
that never touches the real registry. All three are compatibility-gated as **Experimental** on
Windows 11 24H2+ x64 and require no administrator rights.

Feasibility gates keep the remaining Phase 5 entries honest and **Unsupported** with explicit
reasons instead of approximating them:

- Start button colour, icon, size, and Start menu surfaces need Start menu XAML or
  visual-tree hooks that are not implemented. Start menu positioning has no supported,
  reversible Windows mechanism.
- Folder sizes and size units need an in-Explorer shell extension or helper hooks.
- Independent dark context menus have no Windows setting (the app theme switch is offered
  separately); the extension-change warning has no supported per-user switch.

## Phase 6 shell/notification feasibility gates and profile engine

All seven shell and notification catalog entries stay **Unsupported** with explicit
feasibility reasons instead of approximating them:

- Native notification placement, monitor selection, and card appearance are owned by the
  shell toast presenter and have no documented per-user settings; changing them requires
  in-process shell hooks that are not implemented in this build.
- Quick Settings button customisation has no documented API or per-user value, and editing
  the shell's opaque panel state is not implemented.
- Windows 11 has no documented Control Center layout API, and the native volume and
  clock/calendar flyouts expose no documented appearance settings.

The profile engine adds saved feature-set snapshots:

- Configuration schema version 3 adds a `profiles` map and `active_profile`; version 0, 1,
  and 2 files migrate automatically on load and import, and exports include saved profiles.
- The new **Profiles** page saves the current feature states and settings under a validated
  name (letters, digits, spaces, `-`, and `_`, up to 40 characters), applies a saved profile,
  or deletes one. Saving over an existing name replaces that profile.
- Applying a profile first restores every currently active feature. If any restore fails,
  the switch is aborted before new features are enabled. Otherwise the profile is applied
  through the normal registry pipeline: unsupported enabled entries are turned off and
  reported, failed enables are reported, features missing from an older profile reset to
  their disabled defaults, and unknown future feature IDs are preserved.
- Profiles are stored in the autosaved per-user configuration and require no administrator
  rights.

## Phase 7 recovery, safe mode, tray, startup, and update checks

- **Crash-recovery journal** (`%LOCALAPPDATA%\Omnimizo\recovery-journal.json`): records the
  current session identity, active feature IDs, and captured original values for the taskbar
  appearance, taskbar behavior, and shell-settings engines before and after mutating actions.
  Exit marks the journal clean only when every feature restore and engine safety net succeeds.
- **Automatic crash recovery & `--safe-mode`**: if the previous session left an unclean
  journal, startup force-restores recorded engine snapshots, disables previously active and
  enabled features in config, saves the config, and enters crash-recovery safe mode. Launching
  with `--safe-mode` skips applying configured features and enters safe mode for the session.
  While safe mode is active, feature toggles, presets, resets, profile Apply, and import-apply
  are locked in both the UI and the registry/host. A **Leave safe mode** control in the
  banner and diagnostics card clears safe mode and applies the stored configuration.
- **Notification-area tray icon**: native `Shell_NotifyIconW` icon on a hidden message-only
  window with left-click Open and right-click Open/Exit menu. Enabling **Close to notification
  area** hides the window to the tray on close instead of exiting; polling continues while
  hidden so Open and Exit still work.
- **Start with Windows**: per-user `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` entry
  (`Omnimizo`) synced from `config.general.start_with_windows` (default `false`), with no
  administrator rights required. Failures revert the setting and surface a warning.
- **Update checks**: opt-in read-only HTTPS check against the public GitHub latest-release API
  via WinHTTP (`check_updates_on_startup` defaults to `false`). Manual checks are always
  available under **Settings → Updates** with a link to open the release page in a browser.
  Omnimizo never downloads or installs updates automatically.
- **Configuration schema version 4**: adds `general` (`start_with_windows`, `close_to_tray`,
  `check_updates_on_startup`), all defaulting to `false`. Version 0–3 files migrate
  automatically on load and import.

## Phase 8 packaging, signing docs, and release workflow

- Versions bumped to `1.0.0` across `omnimizo` and `omnimizo-helper`.
- `packaging/wix/omnimizo.wxs` builds a per-user WiX v5 MSI installing into
  `%LOCALAPPDATA%\Programs\Omnimizo` with a Start menu shortcut (no admin required).
- `packaging/msix/AppxManifest.xml` packs an x64 `runFullTrust` MSIX with `makeappx.exe` and
  generated icon assets.
- CI uploads unsigned portable, `.zip`, `.msi`, and `.msix` artifacts on every run.
- `.github/workflows/release.yml` runs on `v*` tags, verifies the tag matches `Cargo.toml`,
  builds all packages, optionally signs `.exe`, `.msi`, and `.msix` when GitHub signing
  secrets are configured, generates `SHA256SUMS.txt`, and publishes a GitHub Release.
- [docs/SIGNING.md](docs/SIGNING.md) documents Authenticode signing, local self-signed MSIX
  sideloading, and why unsigned CI MSIX packages cannot be installed directly without signing.

## Roadmap

- Phase 1: foundation, configuration, feature registry, CI
- Phase 2: full interface and theme engine
- Phase 3: native taskbar appearance engine
- Phase 4: native taskbar behavior + helper infrastructure
- Phase 5: Start menu and File Explorer feasibility gates
- Phase 6: shell/notification feasibility gates and profile engine
- Phase 7: tray, startup, safe mode, recovery journal, update checks
- Phase 8: packaging (portable, MSI, MSIX), signing docs, release workflow (v1.0.0)

See `docs/superpowers/specs/2026-12-27-omnimizo-design.md` for the design and feasibility
policy. Features that cannot be implemented natively and reversibly are marked Unsupported
with a reason instead of being simulated.
