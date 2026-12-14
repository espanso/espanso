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
use espanso_config::edit::{add_match, YAMLMatch};

pub(crate) fn add_subcommand() -> App<'static> {
    SubCommand::with_name("add")
        .about("Add a new match to a match file")
        .arg(
            Arg::with_name("trigger")
                .short('t')
                .long("trigger")
                .help("Trigger string for the match (can be specified multiple times)")
                .required(false)
                .takes_value(true)
                .multiple(true)
                .number_of_values(1),
        )
        .arg(
            Arg::with_name("regex")
                .long("regex")
                .help("Regular expression trigger for the match")
                .required(false)
                .takes_value(true),
        )
        .arg(
            Arg::with_name("replace")
                .short('r')
                .long("replace")
                .help("Replacement text for the match")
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
            Arg::with_name("label")
                .short('l')
                .long("label")
                .help("Optional human-readable label for the match")
                .required(false)
                .takes_value(true),
        )
        .arg(
            Arg::with_name("word")
                .short('w')
                .long("word")
                .help("Only trigger the match on word boundaries")
                .required(false)
                .takes_value(false),
        )
        .arg(
            Arg::with_name("propagate-case")
                .long("propagate-case")
                .help("Propagate the case of the trigger to the replacement")
                .required(false)
                .takes_value(false),
        )
}

pub fn add_main(cli_args: &ArgMatches, config_dir: &Path) -> Result<()> {
    let triggers: Vec<String> = cli_args
        .values_of("trigger")
        .map(|vals| vals.map(ToString::to_string).collect())
        .unwrap_or_default();
    let regex = cli_args.value_of("regex").map(ToString::to_string);

    if !triggers.is_empty() && regex.is_some() {
        bail!("cannot specify both --trigger and --regex");
    }
    if triggers.is_empty() && regex.is_none() {
        bail!("either --trigger or --regex must be provided");
    }
    if triggers.iter().any(|t| t.trim().is_empty()) {
        bail!("--trigger value cannot be empty or whitespace-only");
    }
    if regex.as_deref().is_some_and(str::is_empty) {
        bail!("--regex value cannot be empty");
    }

    let replace = cli_args
        .value_of("replace")
        .context("--replace is required")?
        .to_string();

    let target_path = super::resolve_match_file(config_dir, cli_args.value_of("file"))?;
    let label = cli_args.value_of("label").map(ToString::to_string);
    let word = cli_args.is_present("word").then_some(true);
    let propagate_case = cli_args.is_present("propagate-case").then_some(true);

    let description = if let Some(regex_val) = &regex {
        format!("regex '{regex_val}'")
    } else if triggers.len() == 1 {
        format!("'{}'", triggers[0])
    } else {
        format!("[{}]", triggers.join(", "))
    };

    let (trigger, triggers_field) = if triggers.is_empty() {
        (None, None)
    } else if triggers.len() == 1 {
        (triggers.into_iter().next(), None)
    } else {
        (None, Some(triggers))
    };

    let entry = YAMLMatch {
        label,
        trigger,
        triggers: triggers_field,
        regex,
        replace: Some(replace),
        word,
        propagate_case,
        ..Default::default()
    };

    let summary = add_match(&target_path, &entry)?;
    println!("Added match {description} to {}", summary.path.display());

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{add_main, add_subcommand};
    use espanso_config::edit::load_match_entries;
    use tempdir::TempDir;

    fn parse_add_args(args: &[&str]) -> clap::ArgMatches {
        add_subcommand().get_matches_from(args)
    }

    #[test]
    fn add_single_trigger_to_default_base() {
        let dir = TempDir::new("match_add_single").unwrap();
        let matches = parse_add_args(&["add", "-t", ":hi", "-r", "hello"]);

        add_main(&matches, dir.path()).unwrap();

        let base_path = dir.path().join("match").join("base.yml");
        let entries = load_match_entries(&base_path).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].parsed.trigger.as_deref(), Some(":hi"));
        assert_eq!(entries[0].parsed.triggers, None);
        assert_eq!(entries[0].parsed.replace.as_deref(), Some("hello"));
    }

    #[test]
    fn add_multi_trigger_entry() {
        let dir = TempDir::new("match_add_multi").unwrap();
        let matches = parse_add_args(&["add", "-t", ":ty", "-t", ":thanks", "-r", "Thank you!"]);

        add_main(&matches, dir.path()).unwrap();

        let base_path = dir.path().join("match").join("base.yml");
        let entries = load_match_entries(&base_path).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].parsed.trigger, None);
        assert_eq!(
            entries[0].parsed.triggers,
            Some(vec![":ty".to_string(), ":thanks".to_string()])
        );
        assert_eq!(entries[0].parsed.replace.as_deref(), Some("Thank you!"));
    }

    #[test]
    fn add_regex_entry() {
        let dir = TempDir::new("match_add_regex").unwrap();
        let matches = parse_add_args(&[
            "add",
            "--regex",
            ":num(?P<n>\\d+)",
            "--replace",
            "number {{n}}",
        ]);

        add_main(&matches, dir.path()).unwrap();

        let base_path = dir.path().join("match").join("base.yml");
        let entries = load_match_entries(&base_path).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].parsed.trigger, None);
        assert_eq!(entries[0].parsed.regex.as_deref(), Some(":num(?P<n>\\d+)"));
        assert_eq!(entries[0].parsed.replace.as_deref(), Some("number {{n}}"));
    }

    #[test]
    fn add_word_propagate_case_label_and_custom_file() {
        let dir = TempDir::new("match_add_flags").unwrap();
        let matches = parse_add_args(&[
            "add",
            "-t",
            "teh",
            "-r",
            "the",
            "-w",
            "--propagate-case",
            "-l",
            "Fix typo",
            "-f",
            "typos",
        ]);

        add_main(&matches, dir.path()).unwrap();

        let custom_path = dir.path().join("match").join("typos.yml");
        let entries = load_match_entries(&custom_path).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].parsed.trigger.as_deref(), Some("teh"));
        assert_eq!(entries[0].parsed.replace.as_deref(), Some("the"));
        assert_eq!(entries[0].parsed.word, Some(true));
        assert_eq!(entries[0].parsed.propagate_case, Some(true));
        assert_eq!(entries[0].parsed.label.as_deref(), Some("Fix typo"));
    }

    #[test]
    fn add_rejects_both_or_neither_trigger_and_regex() {
        let dir = TempDir::new("match_add_validation").unwrap();

        let both = parse_add_args(&["add", "-t", ":a", "--regex", "b", "-r", "c"]);
        assert!(add_main(&both, dir.path()).is_err());

        let neither = parse_add_args(&["add", "-r", "c"]);
        assert!(add_main(&neither, dir.path()).is_err());
    }

    #[test]
    fn add_rejects_config_targets() {
        let dir = TempDir::new("match_add_config_reject").unwrap();

        let default_target = parse_add_args(&["add", "-t", ":a", "-r", "b", "-f", "default"]);
        assert!(add_main(&default_target, dir.path()).is_err());

        let config_path =
            parse_add_args(&["add", "-t", ":a", "-r", "b", "-f", "config/default.yml"]);
        assert!(add_main(&config_path, dir.path()).is_err());
    }

    #[test]
    fn add_rejects_whitespace_only_trigger_allows_space_delimited_and_resolves_custom_yml() {
        let dir = TempDir::new("match_add_ws_and_file").unwrap();

        let ws_only = parse_add_args(&["add", "-t", "   ", "-r", "b"]);
        assert!(add_main(&ws_only, dir.path()).is_err());

        let spaced = parse_add_args(&["add", "-t", " teh ", "-r", " the ", "-f", "custom.yml"]);
        add_main(&spaced, dir.path()).unwrap();

        let expected_path = dir.path().join("match").join("custom.yml");
        assert!(expected_path.is_file());
        assert!(!dir.path().join("custom.yml").exists());
        let entries = load_match_entries(&expected_path).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].parsed.trigger.as_deref(), Some(" teh "));
    }
}
