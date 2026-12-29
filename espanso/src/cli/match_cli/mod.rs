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

use espanso_config::edit::RevConflictError;

use super::{CliModule, CliModuleArgs};
use crate::exit_code::{MATCH_FAILURE, MATCH_REV_CONFLICT, MATCH_SUCCESS};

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

    if let Some(sub) = cli_args.subcommand_matches("remove") {
        return match edit::remove_main(sub, &paths) {
            Ok(()) => MATCH_SUCCESS,
            Err(err) => {
                eprintln!("unable to remove match: {err:?}");
                if err.downcast_ref::<RevConflictError>().is_some() {
                    MATCH_REV_CONFLICT
                } else {
                    MATCH_FAILURE
                }
            }
        };
    }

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
    } else {
        Err("Invalid use, please run 'espanso match --help' to get more information.".to_string())
    };

    if let Err(msg) = result {
        eprintln!("{msg}");
        return MATCH_FAILURE;
    }
    MATCH_SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::path::Paths;
    use clap::SubCommand;
    use tempdir::TempDir;

    #[test]
    fn match_main_returns_conflict_exit_code_on_stale_rev() {
        let dir = TempDir::new("cli_match_exit_code").unwrap();
        let paths = Paths {
            config: dir.path().to_path_buf(),
            runtime: dir.path().join("runtime"),
            packages: dir.path().join("match").join("packages"),
            is_portable_mode: false,
        };
        let file = dir.path().join("match").join("base.yml");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let yaml = "matches:\n  - trigger: \":hi\"\n    replace: \"hello\"\n";
        std::fs::write(&file, yaml).unwrap();
        let rev = espanso_config::edit::file_rev(yaml.as_bytes());

        let run = |cmd: &str| {
            let cli_args = SubCommand::with_name("match")
                .subcommand(remove_subcommand())
                .get_matches_from(cmd.split_whitespace());
            match_main(CliModuleArgs {
                paths: Some(paths.clone()),
                cli_args: Some(cli_args),
                ..Default::default()
            })
        };

        let stale = "sha256:0000000000000000000000000000000000000000000000000000000000000000";
        assert_eq!(
            run(&format!("match remove -f base.yml --index 0 --rev {stale}")),
            MATCH_REV_CONFLICT
        );
        assert_eq!(
            run("match remove -f base.yml --index 0 --rev sha256:0000"),
            MATCH_FAILURE
        );
        assert_eq!(
            run(&format!("match remove -f base.yml -t :hi --rev {stale}")),
            MATCH_REV_CONFLICT
        );
        assert_eq!(
            run(&format!("match remove -f base.yml --index 0 --rev {rev}")),
            MATCH_SUCCESS
        );
    }
}
