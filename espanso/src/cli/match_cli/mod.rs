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

use std::path::{Path, PathBuf};

use anyhow::Result;

use super::{CliModule, CliModuleArgs};

mod add;
mod exec;
mod list;
mod remove;

pub(crate) use add::add_subcommand;
pub(crate) use remove::remove_subcommand;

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

    if let Some(sub_args) = cli_args.subcommand_matches("list") {
        let config_result = match crate::config::load_config(&paths.config) {
            Ok(result) => result,
            Err(err) => {
                eprintln!("unable to load config: {err:?}");
                return 1;
            }
        };
        if let Err(err) = list::list_main(
            sub_args,
            config_result.config_store,
            config_result.match_store,
        ) {
            eprintln!("unable to list matches: {err:?}");
            return 1;
        }
    } else if let Some(sub_args) = cli_args.subcommand_matches("exec") {
        if let Err(err) = exec::exec_main(sub_args, &paths) {
            eprintln!("unable to exec match: {err:?}");
            return 1;
        }
    } else if let Some(sub_args) = cli_args.subcommand_matches("add") {
        if let Err(err) = add::add_main(sub_args, &paths.config) {
            eprintln!("unable to add match: {err:?}");
            return 1;
        }
    } else if let Some(sub_args) = cli_args.subcommand_matches("remove") {
        if let Err(err) = remove::remove_main(sub_args, &paths.config) {
            eprintln!("unable to remove match: {err:?}");
            return 1;
        }
    } else {
        eprintln!("Invalid use, please run 'espanso match --help' to get more information.");
        return 1;
    }

    0
}

pub(super) fn resolve_match_file(config_dir: &Path, target: Option<&str>) -> Result<PathBuf> {
    Ok(espanso_config::edit::resolve_match_path(
        config_dir, target,
    )?)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::resolve_match_file;

    #[test]
    fn resolve_match_file_accepts_valid_targets_inside_match_dir() {
        let config_dir = Path::new("/tmp/espanso-config");

        assert_eq!(
            resolve_match_file(config_dir, None).unwrap(),
            config_dir.join("match").join("base.yml")
        );
        assert_eq!(
            resolve_match_file(config_dir, Some("base")).unwrap(),
            config_dir.join("match").join("base.yml")
        );
        assert_eq!(
            resolve_match_file(config_dir, Some("custom")).unwrap(),
            config_dir.join("match").join("custom.yml")
        );
        assert_eq!(
            resolve_match_file(config_dir, Some("custom.yml")).unwrap(),
            config_dir.join("match").join("custom.yml")
        );
        assert_eq!(
            resolve_match_file(config_dir, Some("match/sub/foo.yml")).unwrap(),
            config_dir.join("match/sub/foo.yml")
        );
        assert_eq!(
            resolve_match_file(config_dir, Some("match/sub/foo.yaml")).unwrap(),
            config_dir.join("match/sub/foo.yaml")
        );
    }

    #[test]
    fn resolve_match_file_rejects_absolute_and_traversal_paths() {
        let config_dir = Path::new("/tmp/espanso-config");

        for invalid in [
            "/etc/passwd.yml",
            "/etc/passwd",
            r"C:\foo.yml",
            "C:/foo.yml",
            r"\\server\share\foo.yml",
            "../../outside.yml",
            "../outside.yml",
            "../../outside",
            "../../..",
            "match/../../outside.yml",
            ".",
            "..",
            "match/..",
        ] {
            assert!(
                resolve_match_file(config_dir, Some(invalid)).is_err(),
                "expected error for {invalid:?}"
            );
        }
    }

    #[test]
    fn resolve_match_file_rejects_empty_and_config_targets() {
        let config_dir = Path::new("/tmp/espanso-config");

        for invalid in ["", "   ", "default", "config/default.yml", "config"] {
            assert!(
                resolve_match_file(config_dir, Some(invalid)).is_err(),
                "expected error for {invalid:?}"
            );
        }
    }
}
