/*
 * This file is part of espanso.
 *
 * Copyright (C) 2019-2021 Federico Terzi
 *
 * espanso is free software: you can redistribute it and/or modify
 * it under the terms of the GNU General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 *
 * espanso is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
 * GNU General Public License for more details.
 *
 * You should have received a copy of the GNU General Public License
 * along with espanso.  If not, see <https://www.gnu.org/licenses/>.
 */

use crate::{
    error_eprintln,
    exit_code::{
        LAUNCHER_ALREADY_RUNNING, LAUNCHER_CONFIG_DIR_POPULATION_FAILURE, LAUNCHER_SUCCESS,
    },
    lock::acquire_daemon_lock,
    path::Paths,
};
use log::error;

use super::{CliModule, CliModuleArgs};

mod accessibility;
mod daemon;
#[cfg(feature = "modulo")]
mod edition_check;
mod util;

pub fn new() -> CliModule {
    #[allow(clippy::needless_update)]
    CliModule {
        requires_paths: true,
        enable_logs: false,
        subcommand: "launcher".to_string(),
        show_in_dock: true,
        entry: launcher_main,
        ..Default::default()
    }
}

fn launcher_main(args: CliModuleArgs) -> i32 {
    let paths = args.paths.expect("missing paths in launcher main");

    // If espanso is already running, show a warning
    let lock_file = acquire_daemon_lock(&paths.runtime);
    if lock_file.is_none() {
        if let Err(err) = util::show_already_running_warning() {
            error_eprintln!("espanso is already running, but unable to show the warning: {err:?}");
        }
        return LAUNCHER_ALREADY_RUNNING;
    }
    drop(lock_file);

    let paths_overrides = args
        .paths_overrides
        .expect("missing paths overrides in launcher main");

    let should_launch_daemon = show_wizard_if_needed(&paths);

    if let Err(err) = crate::config::populate_default_config(&paths.config) {
        error!("Error populating the config directory: {err:?}");

        // TODO: show an error message with GUI
        return LAUNCHER_CONFIG_DIR_POPULATION_FAILURE;
    }

    if should_launch_daemon {
        // We hide the dock icon on macOS to avoid having it around when the daemon is running
        #[cfg(target_os = "macos")]
        {
            espanso_mac_utils::convert_to_background_app();
        }

        daemon::launch_daemon(&paths_overrides).expect("failed to launch daemon");
    }

    LAUNCHER_SUCCESS
}

/// Show the first-run wizard if any of its pages is needed.
///
/// Returns whether the daemon should be launched afterwards.
#[cfg(feature = "modulo")]
fn show_wizard_if_needed(paths: &Paths) -> bool {
    use crate::preferences::Preferences;
    use espanso_modulo::wizard::{MigrationResult, WizardHandlers, WizardOptions};

    let icon_paths =
        crate::icon::load_icon_paths(&paths.runtime).expect("unable to load icon paths");

    let preferences =
        crate::preferences::get_default(&paths.runtime).expect("unable to initialize preferences");

    let is_welcome_page_enabled = !preferences.has_completed_wizard();

    let is_move_bundle_page_enabled = crate::cli::util::is_subject_to_app_translocation_on_macos();

    let is_legacy_version_page_enabled = false;
    let is_legacy_version_running_handler = Box::new(util::is_legacy_version_running);

    let (is_wrong_edition_page_enabled, wrong_edition_detected_os) =
        edition_check::is_wrong_edition();

    let is_migrate_page_enabled = false;
    let backup_and_migrate_handler = Box::new(move || MigrationResult::Success);

    let is_auto_start_page_enabled =
        !preferences.has_selected_auto_start_option() && !cfg!(target_os = "linux");
    let preferences_clone = preferences.clone();
    let auto_start_handler = Box::new(move |auto_start| {
        preferences_clone.set_has_selected_auto_start_option(true);

        if auto_start {
            match util::configure_auto_start(true) {
                Ok(()) => true,
                Err(error) => {
                    eprintln!("Service register returned error: {error}");
                    false
                }
            }
        } else {
            true
        }
    });

    let is_add_path_page_enabled =
        if cfg!(not(target_os = "linux")) && !preferences.has_completed_wizard() {
            if cfg!(target_os = "macos") {
                !crate::path::is_espanso_in_path()
            } else if paths.is_portable_mode {
                false
            } else {
                !crate::path::is_espanso_in_path()
            }
        } else {
            false
        };
    let add_to_path_handler = Box::new(move || match util::add_espanso_to_path() {
        Ok(()) => true,
        Err(error) => {
            eprintln!("Add to path returned error: {error}");
            false
        }
    });

    let is_accessibility_page_enabled = if cfg!(target_os = "macos") {
        !accessibility::is_accessibility_enabled()
    } else {
        false
    };
    let is_accessibility_enabled_handler = Box::new(accessibility::is_accessibility_enabled);
    let enable_accessibility_handler = Box::new(move || {
        accessibility::prompt_enable_accessibility();
    });

    let on_completed_handler = Box::new(move || {
        preferences.set_completed_wizard(true);
    });

    // Only show the wizard if a panel should be displayed
    if is_welcome_page_enabled
        || is_move_bundle_page_enabled
        || is_auto_start_page_enabled
        || is_add_path_page_enabled
        || is_accessibility_page_enabled
        || is_wrong_edition_page_enabled
    {
        espanso_modulo::wizard::show(WizardOptions {
            version: crate::VERSION.to_string(),
            is_welcome_page_enabled,
            is_move_bundle_page_enabled,
            is_legacy_version_page_enabled,
            is_wrong_edition_page_enabled,
            is_migrate_page_enabled,
            is_auto_start_page_enabled,
            is_add_path_page_enabled,
            is_accessibility_page_enabled,
            window_icon_path: icon_paths
                .wizard_icon
                .map(|path| path.to_string_lossy().to_string()),
            welcome_image_path: icon_paths
                .logo_no_background
                .map(|path| path.to_string_lossy().to_string()),
            accessibility_image_1_path: icon_paths
                .accessibility_image_1
                .map(|path| path.to_string_lossy().to_string()),
            accessibility_image_2_path: icon_paths
                .accessibility_image_2
                .map(|path| path.to_string_lossy().to_string()),
            detected_os: wrong_edition_detected_os,
            handlers: WizardHandlers {
                is_legacy_version_running: Some(is_legacy_version_running_handler),
                backup_and_migrate: Some(backup_and_migrate_handler),
                auto_start: Some(auto_start_handler),
                add_to_path: Some(add_to_path_handler),
                enable_accessibility: Some(enable_accessibility_handler),
                is_accessibility_enabled: Some(is_accessibility_enabled_handler),
                on_completed: Some(on_completed_handler),
            },
        })
    } else {
        true
    }
}

/// There is no wizard without modulo yet, so launch the daemon directly.
///
/// The wizard preferences are left untouched, so that the wizard can still be
/// shown once it's available.
#[cfg(not(feature = "modulo"))]
fn show_wizard_if_needed(_: &Paths) -> bool {
    true
}
