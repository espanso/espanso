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

use super::{CliModule, CliModuleArgs};

mod edit;
mod exec;
mod list;

pub(crate) use edit::{add_subcommand, remove_subcommand};

pub fn new() -> CliModule {
    CliModule {
        requires_paths: true,
        subcommand: "match".to_string(),
        entry: match_main,
        ..Default::default()
    }
}

fn match_main(args: CliModuleArgs) -> i32 {
    let cli_args = args.cli_args.expect("missing cli_args");
    let paths = args.paths.expect("missing paths");

    let result = if let Some(sub) = cli_args.subcommand_matches("list") {
        if sub.is_present("file") {
            list::list_file_main(sub, &paths)
                .map_err(|err| format!("unable to list matches: {err:?}"))
        } else {
            crate::config::load_config(&paths.config)
                .and_then(|cfg| list::list_main(sub, cfg.config_store, cfg.match_store))
                .map_err(|err| format!("unable to list matches: {err:?}"))
        }
    } else if let Some(sub) = cli_args.subcommand_matches("exec") {
        exec::exec_main(sub, &paths).map_err(|err| format!("unable to exec match: {err:?}"))
    } else if let Some(sub) = cli_args.subcommand_matches("add") {
        edit::add_main(sub, &paths).map_err(|err| format!("unable to add match: {err:?}"))
    } else if let Some(sub) = cli_args.subcommand_matches("remove") {
        edit::remove_main(sub, &paths).map_err(|err| format!("unable to remove match: {err:?}"))
    } else {
        Err("Invalid use, please run 'espanso match --help' to get more information.".to_string())
    };

    if let Err(msg) = result {
        eprintln!("{msg}");
        return 1;
    }
    0
}
