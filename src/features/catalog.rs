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
        ),
        FeatureMetadata::planned(
            "start.button_icon",
            "Custom Start button icon",
            "Replace the native Start button artwork with a custom image.",
            StartMenu,
            Automatic,
        ),
        FeatureMetadata::planned(
            "start.transparency",
            "Start menu transparency",
            "Make the native Start menu background translucent.",
            StartMenu,
            Automatic,
        ),
        FeatureMetadata::planned(
            "start.button_size",
            "Start button size",
            "Change the size of the native Start button.",
            StartMenu,
            Automatic,
        ),
        FeatureMetadata::planned(
            "start.position",
            "Start menu positioning",
            "Reposition the native Start menu on screen.",
            StartMenu,
            Automatic,
        ),
        FeatureMetadata::planned(
            "start.appearance",
            "Start menu appearance",
            "Customise colours and surfaces of the native Start menu.",
            StartMenu,
            Automatic,
        ),
        // File Explorer
        FeatureMetadata::planned(
            "explorer.folder_sizes",
            "Show folder sizes",
            "Show folder sizes in native File Explorer windows using bounded background work.",
            FileExplorer,
            Automatic,
        ),
        FeatureMetadata::planned(
            "explorer.size_units",
            "Human-readable sizes",
            "Display sizes in familiar units, including IEC units such as KiB and MiB.",
            FileExplorer,
            Automatic,
        ),
        FeatureMetadata::planned(
            "explorer.dark_context_menu",
            "Dark context menus",
            "Use dark native Explorer context menus independently of the system theme.",
            FileExplorer,
            Automatic,
        ),
        FeatureMetadata::planned(
            "explorer.context_menu_style",
            "Custom context menu appearance",
            "Customise the look of native File Explorer context menus.",
            FileExplorer,
            Automatic,
        ),
        FeatureMetadata::planned(
            "explorer.extension_warning",
            "Disable extension warning",
            "Skip the confirmation shown when changing a file's extension.",
            FileExplorer,
            Automatic,
        ),
        FeatureMetadata::planned(
            "explorer.spacing",
            "Explorer spacing",
            "Adjust item density and spacing in native File Explorer windows.",
            FileExplorer,
            Automatic,
        ),
        // Shell and notifications
        FeatureMetadata::planned(
            "shell.notification_position",
            "Notification placement",
            "Move native notification banners to another screen corner.",
            ShellNotifications,
            Automatic,
        ),
        FeatureMetadata::planned(
            "shell.notification_monitor",
            "Notification monitor",
            "Choose which monitor displays native notifications.",
            ShellNotifications,
            Automatic,
        ),
        FeatureMetadata::planned(
            "shell.notification_appearance",
            "Notification appearance",
            "Customise the appearance of native notification cards.",
            ShellNotifications,
            Automatic,
        ),
        FeatureMetadata::planned(
            "shell.quick_settings",
            "Quick Settings buttons",
            "Customise the buttons shown in the native Quick Settings panel.",
            ShellNotifications,
            Automatic,
        ),
        FeatureMetadata::planned(
            "shell.control_center",
            "Control Center",
            "Customise the layout of the native Control Center.",
            ShellNotifications,
            Automatic,
        ),
        FeatureMetadata::planned(
            "shell.volume_overlay",
            "Volume overlay",
            "Customise the native volume flyout shown when volume changes.",
            ShellNotifications,
            Automatic,
        ),
        FeatureMetadata::planned(
            "shell.clock_calendar",
            "Clock and calendar",
            "Customise the appearance of the native clock and calendar flyout.",
            ShellNotifications,
            Automatic,
        ),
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
        const BACKED_IDS: [&str; 7] = [
            "taskbar.appearance",
            "taskbar.floating",
            "taskbar.per_monitor",
            "taskbar.dynamic",
            "taskbar.auto_hide",
            "taskbar.size",
            "taskbar.alignment",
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
}
