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

use std::path::Path;

use anyhow::{bail, Context, Result};
use clap::{App, Arg, ArgMatches, SubCommand};
use espanso_config::edit::{load_match_entries, remove_matches, YAMLMatch};

pub(crate) fn remove_subcommand() -> App<'static> {
    SubCommand::with_name("remove")
        .about("Remove a match from a match file")
        .arg(
            Arg::with_name("trigger")
                .short('t')
                .long("trigger")
                .help("Trigger or regex string of the match to remove")
                .required(true)
                .takes_value(true),
        )
        .arg(
            Arg::with_name("file")
                .short('f')
                .long("file")
                .help("Target match file (defaults to match/base.yml)")
                .required(false)
                .takes_value(true),
        )
        .arg(
            Arg::with_name("all")
                .long("all")
                .help("Remove all matching entries in the file")
                .required(false)
                .takes_value(false),
        )
}

pub fn remove_main(cli_args: &ArgMatches, config_dir: &Path) -> Result<()> {
    let needle = cli_args
        .value_of("trigger")
        .context("--trigger is required")?;
    if needle.is_empty() {
        bail!("--trigger value cannot be empty");
    }

    let target_path = super::resolve_match_file(config_dir, cli_args.value_of("file"))?;
    let remove_all = cli_args.is_present("all");

    let entries = load_match_entries(&target_path)
        .with_context(|| format!("failed to load matches from {}", target_path.display()))?;

    let matching_indices: Vec<usize> = entries
        .iter()
        .filter(|entry| entry_matches_trigger(&entry.parsed, needle))
        .map(|entry| entry.index)
        .collect();

    if matching_indices.is_empty() {
        bail!("no match found for '{needle}' in {}", target_path.display());
    }

    if matching_indices.len() > 1 && !remove_all {
        bail!(
            "found {} matches for '{needle}' in {}; pass --all to remove all matching entries",
            matching_indices.len(),
            target_path.display()
        );
    }

    let removed_count = matching_indices.len();
    remove_matches(&target_path, &matching_indices)?;

    if removed_count == 1 {
        println!("Removed match '{needle}' from {}", target_path.display());
    } else {
        println!(
            "Removed {removed_count} matches for '{needle}' from {}",
            target_path.display()
        );
    }

    Ok(())
}

fn entry_matches_trigger(entry: &YAMLMatch, needle: &str) -> bool {
    entry.all_triggers().into_iter().any(|t| t == needle) || entry.regex.as_deref() == Some(needle)
}

#[cfg(test)]
mod tests {
    use super::{remove_main, remove_subcommand};
    use espanso_config::edit::load_match_entries;
    use tempdir::TempDir;

    fn parse_remove_args(args: &[&str]) -> clap::ArgMatches {
        remove_subcommand().get_matches_from(args)
    }

    #[test]
    fn remove_single_match() {
        let dir = TempDir::new("match_remove_single").unwrap();
        let match_dir = dir.path().join("match");
        std::fs::create_dir_all(&match_dir).unwrap();
        let base_yml = match_dir.join("base.yml");
        std::fs::write(
            &base_yml,
            "matches:\n  - trigger: \":hi\"\n    replace: \"hello\"\n  - trigger: \":bye\"\n    replace: \"goodbye\"\n",
        )
        .unwrap();

        let matches = parse_remove_args(&["remove", "-t", ":hi"]);
        remove_main(&matches, dir.path()).unwrap();

        let entries = load_match_entries(&base_yml).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].parsed.trigger.as_deref(), Some(":bye"));
    }

    #[test]
    fn remove_rejects_ambiguous_matches_without_all() {
        let dir = TempDir::new("match_remove_ambiguous").unwrap();
        let match_dir = dir.path().join("match");
        std::fs::create_dir_all(&match_dir).unwrap();
        let base_yml = match_dir.join("base.yml");
        let original = "matches:\n  - trigger: \":dup\"\n    replace: \"first\"\n  - trigger: \":keep\"\n    replace: \"stay\"\n  - triggers: [\":dup\", \":other\"]\n    replace: \"second\"\n";
        std::fs::write(&base_yml, original).unwrap();

        let matches = parse_remove_args(&["remove", "-t", ":dup"]);
        let err = remove_main(&matches, dir.path()).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("2 matches"));
        assert!(msg.contains("--all"));
        assert_eq!(std::fs::read_to_string(&base_yml).unwrap(), original);
    }

    #[test]
    fn remove_multiple_matches_with_all() {
        let dir = TempDir::new("match_remove_all").unwrap();
        let match_dir = dir.path().join("match");
        std::fs::create_dir_all(&match_dir).unwrap();
        let base_yml = match_dir.join("base.yml");
        std::fs::write(
            &base_yml,
            "matches:\n  - trigger: \":dup\"\n    replace: \"first\"\n  - trigger: \":keep\"\n    replace: \"stay\"\n  - triggers: [\":dup\", \":other\"]\n    replace: \"second\"\n  - trigger: \":dup\"\n    replace: \"third\"\n",
        )
        .unwrap();

        let matches = parse_remove_args(&["remove", "-t", ":dup", "--all"]);
        remove_main(&matches, dir.path()).unwrap();

        let entries = load_match_entries(&base_yml).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].parsed.trigger.as_deref(), Some(":keep"));
    }

    #[test]
    fn remove_regex_match_from_custom_file() {
        let dir = TempDir::new("match_remove_regex").unwrap();
        let match_dir = dir.path().join("match");
        std::fs::create_dir_all(&match_dir).unwrap();
        let custom_yml = match_dir.join("custom.yml");
        std::fs::write(
            &custom_yml,
            "matches:\n  - regex: \":num(?P<n>\\\\d+)\"\n    replace: \"n={{n}}\"\n",
        )
        .unwrap();

        let matches = parse_remove_args(&["remove", "-t", ":num(?P<n>\\d+)", "-f", "custom"]);
        remove_main(&matches, dir.path()).unwrap();

        let entries = load_match_entries(&custom_yml).unwrap();
        assert!(entries.is_empty());
    }

    #[test]
    fn remove_errors_when_not_found_or_config_target() {
        let dir = TempDir::new("match_remove_errors").unwrap();
        let match_dir = dir.path().join("match");
        std::fs::create_dir_all(&match_dir).unwrap();
        std::fs::write(
            match_dir.join("base.yml"),
            "matches:\n  - trigger: \":hi\"\n    replace: \"hello\"\n",
        )
        .unwrap();

        let missing = parse_remove_args(&["remove", "-t", ":nope"]);
        assert!(remove_main(&missing, dir.path()).is_err());

        let config_target = parse_remove_args(&["remove", "-t", ":hi", "-f", "default"]);
        assert!(remove_main(&config_target, dir.path()).is_err());
    }

    #[test]
    fn remove_custom_yml_resolves_inside_match_dir() {
        let dir = TempDir::new("match_remove_custom_yml").unwrap();
        let match_dir = dir.path().join("match");
        std::fs::create_dir_all(&match_dir).unwrap();
        let custom_yml = match_dir.join("custom.yml");
        std::fs::write(
            &custom_yml,
            "matches:\n  - trigger: \":a\"\n    replace: \"1\"\n  - trigger: \":b\"\n    replace: \"2\"\n",
        )
        .unwrap();

        let matches = parse_remove_args(&["remove", "-t", ":a", "-f", "custom.yml"]);
        remove_main(&matches, dir.path()).unwrap();

        let entries = load_match_entries(&custom_yml).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].parsed.trigger.as_deref(), Some(":b"));
    }
}
