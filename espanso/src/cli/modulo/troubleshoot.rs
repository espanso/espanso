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

use std::io::Write;
use std::path::Path;

use crate::gui::modulo::troubleshoot::{
    TroubleshootAnswer, TroubleshootErrorLevel, TroubleshootRequest,
};
use crate::icon::IconPaths;
use clap::ArgMatches;
use espanso_modulo::troubleshooting::{
    ErrorLevel, ErrorRecord, ErrorSet, TroubleshootingHandlers, TroubleshootingOptions,
};

pub fn troubleshoot_main(matches: &ArgMatches, icon_paths: &IconPaths) -> i32 {
    let input_file = matches
        .value_of("input_file")
        .expect("missing input, please specify the -i option");
    let data = if input_file == "-" {
        std::io::read_to_string(std::io::stdin()).expect("unable to obtain input from stdin")
    } else {
        std::fs::read_to_string(input_file).expect("unable to read input file")
    };
    let request: TroubleshootRequest =
        serde_json::from_str(&data).expect("unable to parse troubleshoot request");

    let dont_show_again_handler = Box::new(|dont_show_again: bool| {
        let answer = serde_json::to_string(&TroubleshootAnswer { dont_show_again })
            .expect("unable to encode answer as JSON");
        // Espanso might have exited in the meantime, so the write can fail
        let _ = writeln!(std::io::stdout(), "{answer}");
    });

    let open_file_handler = Box::new(move |file_path: &Path| {
        if let Err(err) = opener::open(file_path) {
            eprintln!("error opening file: {err}");
        }
    });

    let error_sets = request
        .error_sets
        .into_iter()
        .map(|error_set| ErrorSet {
            file: error_set.file,
            errors: error_set
                .errors
                .into_iter()
                .map(|error| ErrorRecord {
                    level: match error.level {
                        TroubleshootErrorLevel::Error => ErrorLevel::Error,
                        TroubleshootErrorLevel::Warning => ErrorLevel::Warning,
                    },
                    message: error.message,
                })
                .collect(),
        })
        .collect();

    espanso_modulo::troubleshooting::show(TroubleshootingOptions {
        window_icon_path: icon_paths
            .wizard_icon
            .as_ref()
            .map(|path| path.to_string_lossy().to_string()),
        error_sets,
        is_fatal_error: request.is_fatal_error,
        handlers: TroubleshootingHandlers {
            dont_show_again_changed: Some(dont_show_again_handler),
            open_file: Some(open_file_handler),
        },
    })
    .expect("troubleshoot GUI returned error");

    0
}
