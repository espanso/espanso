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

use crate::gui::modulo::welcome::WelcomeRequest;
use crate::icon::IconPaths;
use clap::ArgMatches;
use espanso_modulo::welcome::{WelcomeHandlers, WelcomeOptions};

pub fn welcome_main(matches: &ArgMatches, icon_paths: &IconPaths) -> i32 {
    let input_file = matches
        .value_of("input_file")
        .expect("missing input, please specify the -i option");
    let data = if input_file == "-" {
        std::io::read_to_string(std::io::stdin()).expect("unable to obtain input from stdin")
    } else {
        std::fs::read_to_string(input_file).expect("unable to read input file")
    };
    let request: WelcomeRequest =
        serde_json::from_str(&data).expect("unable to parse welcome request");

    espanso_modulo::welcome::show(WelcomeOptions {
        window_icon_path: icon_paths
            .wizard_icon
            .as_ref()
            .map(|path| path.to_string_lossy().to_string()),
        tray_image_path: icon_paths
            .tray_explain_image
            .as_ref()
            .map(|path| path.to_string_lossy().to_string()),
        is_already_running: request.is_already_running,
        // The welcome window doesn't show the "don't show again" option
        handlers: WelcomeHandlers {
            dont_show_again_changed: None,
        },
    });

    0
}
