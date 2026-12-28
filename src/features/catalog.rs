//! Planned feature catalog.
//!
//! Entries whose native backend exists are reported as Experimental and wired to a runtime
//! by `features::builtin`. Every other entry stays unavailable with the reason it cannot be
//! offered yet; the catalog is the single place where planned capabilities are declared to
//! the registry and UI.

use super::lifecycle::{Availability, Category, FeatureMetadata, Restoration};

/// All Omnimizo features in display order.
pub fn planned_features() -> Vec<FeatureMetadata> {
    use Category::{
        FileExplorer, ShellNotifications, StartMenu, TaskbarAppearance, TaskbarBehavior,
    };
    use Restoration::Automatic;

    vec![
        // Taskbar appearance
        FeatureMetadata::planned(
            "taskbar.appearance",
            "Taskbar background",
            "Transparent, acrylic, blurred, or solid native taskbar backgrounds with custom colour and opacity.",
            TaskbarAppearance,
            Automatic,
        )
        .with_availability(Availability::Experimental),
        FeatureMetadata::planned(
            "taskbar.floating",
            "Floating taskbar",
            "Inset the native taskbar from screen edges with rounded corners and configurable margins.",
            TaskbarAppearance,
            Automatic,
        )
        .with_availability(Availability::Experimental),
        FeatureMetadata::planned(
            "taskbar.per_monitor",
            "Per-monitor taskbar",
            "Give each connected monitor its own native taskbar appearance and preset.",
            TaskbarAppearance,
            Automatic,
        )
        .with_availability(Availability::Experimental),
        FeatureMetadata::planned(
            "taskbar.dynamic",
            "Dynamic appearance",
            "Switch taskbar appearance automatically for maximised windows and the Start menu.",
            TaskbarAppearance,
            Automatic,
        )
        .with_availability(Availability::Experimental),
        // Taskbar behavior
        FeatureMetadata::planned(
            "taskbar.auto_hide",
            "Auto-hide taskbar",
            "Turn the native taskbar auto-hide state on or off and restore the previous state when disabled.",
            TaskbarBehavior,
            Automatic,
        )
        .with_availability(Availability::Experimental),
        FeatureMetadata::planned(
            "taskbar.size",
            "Taskbar size",
            "Choose the native taskbar's small, medium, or large preset (TaskbarSi). Explorer may need a restart to apply it.",
            TaskbarBehavior,
            Automatic,
        )
        .with_availability(Availability::Experimental),
        FeatureMetadata::planned(
            "taskbar.alignment",
            "Taskbar alignment",
            "Align native taskbar buttons to the centre or the left edge (TaskbarAl). Explorer may need a restart to apply it.",
            TaskbarBehavior,
            Automatic,
        )
        .with_availability(Availability::Experimental),
        FeatureMetadata::planned(
            "taskbar.magnification",
            "Hover magnification",
            "Magnify native taskbar icons under the pointer with a smooth dock-like motion.",
            TaskbarBehavior,
            Automatic,
        )
        .with_availability(Availability::Unsupported(
            "Requires in-process Explorer helper hooks that are not implemented in this build.".into(),
        )),
        FeatureMetadata::planned(
            "taskbar.hide_buttons",
            "Hide selected buttons",
            "Hide chosen native taskbar buttons while keeping the applications running.",
            TaskbarBehavior,
            Automatic,
        )
        .with_availability(Availability::Unsupported(
            "Requires in-process Explorer helper hooks that are not implemented in this build.".into(),
        )),
        FeatureMetadata::planned(
            "taskbar.scroll_volume",
            "Scroll to control volume",
            "Use the mouse wheel over the native taskbar to adjust system volume.",
            TaskbarBehavior,
            Automatic,
        )
        .with_availability(Availability::Unsupported(
            "Requires low-level taskbar input hooks that are not implemented in this build.".into(),
        )),
        FeatureMetadata::planned(
            "taskbar.context_menu",
            "Taskbar context menu",
            "Add Omnimizo actions to the native taskbar context menu.",
            TaskbarBehavior,
            Automatic,
        )
        .with_availability(Availability::Unsupported(
            "Requires shell menu integration hooks that are not implemented in this build.".into(),
        )),
        // Start menu
        FeatureMetadata::planned(
            "start.button_color",
            "Start button colour",
            "Recolour the native Start button independently of the taskbar.",
            StartMenu,
            Automatic,
        )
        .with_availability(Availability::Unsupported(
            "Requires Start menu visual-tree hooks or XAML patching that are not implemented in this build.".into(),
        )),
        FeatureMetadata::planned(
            "start.button_icon",
            "Custom Start button icon",
            "Replace the native Start button artwork with a custom image.",
            StartMenu,
            Automatic,
        )
        .with_availability(Availability::Unsupported(
            "Replacing Start button artwork requires shell resource or XAML patching that is not implemented in this build.".into(),
        )),
        FeatureMetadata::planned(
            "start.transparency",
            "Start menu transparency",
            "Turn Windows transparency effects on or off, which controls whether the native Start menu background is translucent.",
            StartMenu,
            Automatic,
        )
        .with_availability(Availability::Experimental),
        FeatureMetadata::planned(
            "start.button_size",
            "Start button size",
            "Change the size of the native Start button.",
            StartMenu,
            Automatic,
        )
        .with_availability(Availability::Unsupported(
            "Resizing the native Start button requires Start menu layout hooks that are not implemented in this build.".into(),
        )),
        FeatureMetadata::planned(
            "start.position",
            "Start menu positioning",
            "Reposition the native Start menu on screen.",
            StartMenu,
            Automatic,
        )
        .with_availability(Availability::Unsupported(
            "Windows does not expose a supported way to move the Start menu, so no reversible native mechanism exists.".into(),
        )),
        FeatureMetadata::planned(
            "start.appearance",
            "Start menu appearance",
            "Customise colours and surfaces of the native Start menu.",
            StartMenu,
            Automatic,
        )
        .with_availability(Availability::Unsupported(
            "Custom Start menu surfaces require Start menu XAML styling hooks that are not implemented in this build.".into(),
        )),
        // File Explorer
        FeatureMetadata::planned(
            "explorer.folder_sizes",
            "Show folder sizes",
            "Show folder sizes in native File Explorer windows using bounded background work.",
            FileExplorer,
            Automatic,
        )
        .with_availability(Availability::Unsupported(
            "Showing folder sizes in Explorer requires an in-Explorer shell extension or helper hooks that are not implemented in this build.".into(),
        )),
        FeatureMetadata::planned(
            "explorer.size_units",
            "Human-readable sizes",
            "Display sizes in familiar units, including IEC units such as KiB and MiB.",
            FileExplorer,
            Automatic,
        )
        .with_availability(Availability::Unsupported(
            "Changing size unit formatting requires patching Explorer's file list, which is not implemented in this build.".into(),
        )),
        FeatureMetadata::planned(
            "explorer.dark_context_menu",
            "Dark context menus",
            "Use dark native Explorer context menus independently of the system theme.",
            FileExplorer,
            Automatic,
        )
        .with_availability(Availability::Unsupported(
            "Windows has no independent per-menu dark mode setting. Use Custom context menu appearance to switch the Windows app theme instead; it affects all apps.".into(),
        )),
        FeatureMetadata::planned(
            "explorer.context_menu_style",
            "Custom context menu appearance",
            "Choose dark or light for the Windows app theme that native File Explorer context menus follow. This also changes the app theme for other apps.",
            FileExplorer,
            Automatic,
        )
        .with_availability(Availability::Experimental),
        FeatureMetadata::planned(
            "explorer.extension_warning",
            "Disable extension warning",
            "Skip the confirmation shown when changing a file's extension.",
            FileExplorer,
            Automatic,
        )
        .with_availability(Availability::Unsupported(
            "Windows does not expose a supported per-user setting to skip the extension-change warning; patching Explorer is not implemented in this build.".into(),
        )),
        FeatureMetadata::planned(
            "explorer.spacing",
            "Explorer spacing",
            "Switch native File Explorer between compact and comfortable item spacing. Explorer windows may need a refresh to apply it.",
            FileExplorer,
            Automatic,
        )
        .with_availability(Availability::Experimental),
        // Shell and notifications
        FeatureMetadata::planned(
            "shell.notification_position",
            "Notification placement",
            "Move native notification banners to another screen corner.",
            ShellNotifications,
            Automatic,
        )
        .with_availability(Availability::Unsupported(
            "Native toast banners are placed by the shell toast presenter, which exposes no documented per-user position setting; moving them requires in-process shell hooks that are not implemented in this build.".into(),
        )),
        FeatureMetadata::planned(
            "shell.notification_monitor",
            "Notification monitor",
            "Choose which monitor displays native notifications.",
            ShellNotifications,
            Automatic,
        )
        .with_availability(Availability::Unsupported(
            "Windows exposes no documented per-user setting to choose the notification monitor; changing it requires in-process shell hooks that are not implemented in this build.".into(),
        )),
        FeatureMetadata::planned(
            "shell.notification_appearance",
            "Notification appearance",
            "Customise the appearance of native notification cards.",
            ShellNotifications,
            Automatic,
        )
        .with_availability(Availability::Unsupported(
            "Native notification cards are rendered by the shell and have no documented appearance setting; customising them requires in-process hooks that are not implemented in this build.".into(),
        )),
        FeatureMetadata::planned(
            "shell.quick_settings",
            "Quick Settings buttons",
            "Customise the buttons shown in the native Quick Settings panel.",
            ShellNotifications,
            Automatic,
        )
        .with_availability(Availability::Unsupported(
            "Windows exposes no documented API or per-user value to reorder or replace Quick Settings buttons; editing the shell's opaque panel state is not implemented in this build.".into(),
        )),
        FeatureMetadata::planned(
            "shell.control_center",
            "Control Center",
            "Customise the layout of the native Control Center.",
            ShellNotifications,
            Automatic,
        )
        .with_availability(Availability::Unsupported(
            "Windows 11 has no documented Control Center layout API; changing the notification centre requires in-process shell hooks that are not implemented in this build.".into(),
        )),
        FeatureMetadata::planned(
            "shell.volume_overlay",
            "Volume overlay",
            "Customise the native volume flyout shown when volume changes.",
            ShellNotifications,
            Automatic,
        )
        .with_availability(Availability::Unsupported(
            "The native volume flyout is rendered by the shell with no documented appearance setting; customising it requires in-process hooks that are not implemented in this build.".into(),
        )),
        FeatureMetadata::planned(
            "shell.clock_calendar",
            "Clock and calendar",
            "Customise the appearance of the native clock and calendar flyout.",
            ShellNotifications,
            Automatic,
        )
        .with_availability(Availability::Unsupported(
            "The clock and calendar flyout is rendered by the shell with no documented appearance setting; customising it requires in-process hooks that are not implemented in this build.".into(),
        )),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn catalog_ids_are_unique_and_valid() {
        let features = planned_features();
        assert!(!features.is_empty());
        let mut ids = BTreeSet::new();
        for feature in features {
            assert!(feature.id.as_str().contains('.'));
            assert!(
                ids.insert(feature.id.clone()),
                "duplicate id {}",
                feature.id
            );
            assert!(!feature.name.trim().is_empty());
            assert!(!feature.description.trim().is_empty());
        }
    }

    #[test]
    fn catalog_has_all_categories() {
        let features = planned_features();
        for category in Category::ALL {
            assert!(
                features.iter().any(|feature| feature.category == category),
                "category {} has no features",
                category.label()
            );
        }
    }

    #[test]
    fn catalog_marks_only_backed_features_available() {
        const BACKED_IDS: [&str; 10] = [
            "taskbar.appearance",
            "taskbar.floating",
            "taskbar.per_monitor",
            "taskbar.dynamic",
            "taskbar.auto_hide",
            "taskbar.size",
            "taskbar.alignment",
            "start.transparency",
            "explorer.context_menu_style",
            "explorer.spacing",
        ];
        let features = planned_features();
        let mut backed = 0;
        for feature in &features {
            if BACKED_IDS.contains(&feature.id.as_str()) {
                assert_eq!(feature.availability, Availability::Experimental);
                backed += 1;
            } else {
                assert!(
                    !feature.availability.is_available(),
                    "{} must not be advertised before a backend exists",
                    feature.id
                );
                assert!(feature.availability.reason().is_some());
            }
        }
        assert_eq!(backed, BACKED_IDS.len());
    }

    #[test]
    fn shell_and_notification_features_have_specific_feasibility_reasons() {
        let generic = Availability::not_implemented()
            .reason()
            .expect("generic reason")
            .to_owned();
        let shell_features: Vec<_> = planned_features()
            .into_iter()
            .filter(|feature| feature.category == Category::ShellNotifications)
            .collect();
        assert_eq!(shell_features.len(), 7);
        for feature in shell_features {
            let reason = feature
                .availability
                .reason()
                .expect("shell feature must explain why it is unavailable");
            assert_ne!(reason, generic, "{} needs a specific reason", feature.id);
            assert!(reason.len() > 40, "{} reason is too vague", feature.id);
        }
    }
}
