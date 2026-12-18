/*
 * This file is part of espanso.
 *
 * Copyright (C) 2019-2026 Federico Terzi and the espanso contributors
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

use std::path::{Component, Path, PathBuf};

use anyhow::{ensure, Context, Result};
use clap::{App, Arg, ArgMatches, SubCommand};
use espanso_config::edit::{add_match, remove_matches, NewMatch};

fn flag(name: &'static str, short: Option<char>, help: &'static str) -> Arg<'static> {
    let arg = Arg::with_name(name).long(name).help(help);
    if let Some(ch) = short {
        arg.short(ch)
    } else {
        arg
    }
}

fn file_arg() -> Arg<'static> {
    flag(
        "file",
        Some('f'),
        "Match file under match/ (default: base.yml)",
    )
    .takes_value(true)
}

pub(crate) fn add_subcommand() -> App<'static> {
    SubCommand::with_name("add")
        .about("Add a new match to a match file")
        .arg(
            flag("trigger", Some('t'), "Trigger string (repeatable)")
                .takes_value(true)
                .multiple(true)
                .number_of_values(1),
        )
        .arg(flag("regex", None, "Regular expression trigger").takes_value(true))
        .arg(
            flag("replace", Some('r'), "Replacement text")
                .required(true)
                .takes_value(true),
        )
        .arg(file_arg())
        .arg(flag("label", Some('l'), "Optional label").takes_value(true))
        .arg(flag("word", Some('w'), "Only trigger on word boundaries"))
        .arg(flag("propagate-case", None, "Propagate trigger casing"))
        .arg(flag(
            "force",
            None,
            "Add even if the trigger or regex already exists in the file",
        ))
}

pub(crate) fn remove_subcommand() -> App<'static> {
    SubCommand::with_name("remove")
        .about("Remove a trigger or match from a match file")
        .arg(
            flag("trigger", Some('t'), "Trigger or regex to remove")
                .required(true)
                .takes_value(true),
        )
        .arg(file_arg())
        .arg(flag(
            "all",
            None,
            "Remove the trigger from all matching entries",
        ))
}

pub fn add_main(cli_args: &ArgMatches, config_dir: &Path) -> Result<()> {
    let target = resolve_match_file(config_dir, cli_args.value_of("file"))?;
    let entry = NewMatch {
        label: cli_args.value_of("label").map(ToString::to_string),
        triggers: cli_args
            .values_of("trigger")
            .map_or_default(|v| v.map(ToString::to_string).collect()),
        regex: cli_args.value_of("regex").map(ToString::to_string),
        replace: cli_args
            .value_of("replace")
            .context("--replace is required")?
            .to_string(),
        word: cli_args.is_present("word"),
        propagate_case: cli_args.is_present("propagate-case"),
    };
    add_match(&target, &entry, cli_args.is_present("force"))?;
    println!("Added match to {}", target.display());
    Ok(())
}

pub fn remove_main(cli_args: &ArgMatches, config_dir: &Path) -> Result<()> {
    let needle = cli_args
        .value_of("trigger")
        .context("--trigger is required")?;
    let target = resolve_match_file(config_dir, cli_args.value_of("file"))?;
    let removed = remove_matches(&target, needle, cli_args.is_present("all"))?;
    println!(
        "Removed '{needle}' from {removed} match entry(ies) in {}",
        target.display()
    );
    Ok(())
}

pub(crate) fn resolve_match_file(config_dir: &Path, target: Option<&str>) -> Result<PathBuf> {
    let match_dir = config_dir.join("match");
    let Some(raw) = target else {
        return Ok(match_dir.join("base.yml"));
    };
    let rel = Path::new(raw.trim());
    let is_safe = !raw.trim().is_empty()
        && raw.trim() != "default"
        && rel.components().all(|c| matches!(c, Component::Normal(_)));
    ensure!(
        is_safe,
        "invalid match file '{raw}': must stay inside match/"
    );

    let stripped = rel.strip_prefix("match").unwrap_or(rel);
    ensure!(
        !stripped.as_os_str().is_empty() && !stripped.starts_with("config"),
        "invalid match file '{raw}': must stay inside match/"
    );
    let has_ext = stripped
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("yml") || e.eq_ignore_ascii_case("yaml"));
    Ok(if has_ext {
        match_dir.join(stripped)
    } else {
        match_dir.join(format!("{}.yml", stripped.display()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempdir::TempDir;

    #[test]
    fn cli_add_remove_and_validation() {
        let dir = TempDir::new("cli_match_edit").unwrap();
        let args = "add -t :ty -t :thanks -r hello -w --propagate-case -l Thanks -f custom";
        let add = add_subcommand().get_matches_from(args.split_whitespace());
        add_main(&add, dir.path()).unwrap();

        let file = dir.path().join("match").join("custom.yml");
        let text = std::fs::read_to_string(&file).unwrap();
        for expected in [
            ":ty",
            ":thanks",
            "hello",
            "word: true",
            "propagate_case: true",
            "Thanks",
        ] {
            assert!(text.contains(expected), "missing {expected} in:\n{text}");
        }

        let dup =
            add_subcommand().get_matches_from(["add", "-t", ":ty", "-r", "again", "-f", "custom"]);
        assert!(add_main(&dup, dir.path()).is_err());

        let forced = add_subcommand()
            .get_matches_from(["add", "-t", ":ty", "-r", "again", "-f", "custom", "--force"]);
        add_main(&forced, dir.path()).unwrap();
        let text_forced = std::fs::read_to_string(&file).unwrap();
        assert!(
            text_forced.contains("hello") && text_forced.contains("again"),
            "{text_forced}"
        );

        let rem = remove_subcommand().get_matches_from([
            "remove",
            "-t",
            ":ty",
            "-f",
            "custom.yml",
            "--all",
        ]);
        remove_main(&rem, dir.path()).unwrap();
        let after = std::fs::read_to_string(&file).unwrap();
        assert!(
            !after.contains(":ty")
                && !after.contains("again")
                && after.contains(":thanks")
                && after.contains("hello"),
            "{after}"
        );

        let rem_last =
            remove_subcommand().get_matches_from(["remove", "-t", ":thanks", "-f", "custom.yml"]);
        remove_main(&rem_last, dir.path()).unwrap();
        let after_last = std::fs::read_to_string(&file).unwrap();
        assert!(
            !after_last.contains(":thanks") && !after_last.contains("hello"),
            "{after_last}"
        );

        let both =
            add_subcommand().get_matches_from(["add", "-t", ":a", "--regex", "b", "-r", "c"]);
        assert!(add_main(&both, dir.path()).is_err());
        for bad in "default config/default.yml match/ ../escape.yml /etc/passwd".split_whitespace()
        {
            assert!(resolve_match_file(dir.path(), Some(bad)).is_err(), "{bad}");
        }
        assert_eq!(
            resolve_match_file(dir.path(), Some("match/sub.yml")).unwrap(),
            dir.path().join("match").join("sub.yml")
        );
    }
}
