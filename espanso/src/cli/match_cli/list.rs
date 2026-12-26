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

use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::ArgMatches;
use espanso_config::{
    config::{AppProperties, ConfigStore},
    edit::{inspect_match_file, InspectedMatch},
    matches::{store::MatchStore, Match, MatchCause},
};
use serde::Serialize;

use super::edit::{abs_base, resolve_match_file};
use crate::path::Paths;

/// Version of the `espanso match list -f <file> --json` output format,
/// described in docs/src/ch04-05-ui-protocol.md. Only increase it for
/// breaking changes.
const MATCH_LIST_FILE_PROTOCOL_VERSION: u32 = 1;

#[derive(Debug, Serialize)]
struct JsonMatchFileOutput {
    protocol_version: u32,
    file: PathBuf,
    rev: String,
    readonly: bool,
    matches: Vec<InspectedMatch>,
}

pub fn list_main(
    cli_args: &ArgMatches,
    config_store: Box<dyn ConfigStore>,
    match_store: Box<dyn MatchStore>,
) -> Result<()> {
    let only_triggers = cli_args.is_present("onlytriggers");
    let preserve_newlines = cli_args.is_present("preservenewlines");

    let class = cli_args.value_of("class");
    let title = cli_args.value_of("title");
    let exec = cli_args.value_of("exec");

    let config = config_store.active(&AppProperties { title, class, exec });
    let match_set = match_store.query(config.match_paths());

    if cli_args.is_present("json") {
        print_matches_as_json(&match_set.matches)?;
    } else {
        print_matches_as_plain(&match_set.matches, only_triggers, preserve_newlines)?;
    }

    Ok(())
}

pub fn list_file_main(cli_args: &ArgMatches, paths: &Paths) -> Result<()> {
    let file = cli_args.value_of("file").context("--file is required")?;
    let output = collect_match_file(paths, file)?;

    if cli_args.is_present("json") {
        println!("{}", serde_json::to_string_pretty(&output)?);
    } else {
        print_inspected_as_plain(
            &output.matches,
            cli_args.is_present("onlytriggers"),
            cli_args.is_present("preservenewlines"),
        );
    }

    Ok(())
}

fn collect_match_file(paths: &Paths, file: &str) -> Result<JsonMatchFileOutput> {
    let (path, readonly) = resolve_match_file(paths, Some(file), true)?;
    let inspected = inspect_match_file(&path)?;
    Ok(JsonMatchFileOutput {
        protocol_version: MATCH_LIST_FILE_PROTOCOL_VERSION,
        file: abs_base(&path)?,
        rev: inspected.rev,
        readonly,
        matches: inspected.matches,
    })
}

fn plain_triggers(item: &InspectedMatch) -> Vec<&str> {
    let e = &item.entry;
    let raw: Vec<&str> = if let Some(t) = e.trigger.as_deref() {
        vec![t]
    } else if let Some(ts) = e.triggers.as_deref() {
        ts.iter().map(String::as_str).collect()
    } else {
        Vec::new()
    };
    let filtered: Vec<&str> = raw.into_iter().filter(|t| !t.trim().is_empty()).collect();
    if !filtered.is_empty() {
        filtered
    } else if let Some(r) = e.regex.as_deref() {
        vec![r]
    } else {
        vec!["(none)"]
    }
}

fn print_inspected_as_plain(
    matches: &[InspectedMatch],
    only_triggers: bool,
    preserve_newlines: bool,
) {
    for item in matches {
        let e = &item.entry;
        let desc = e
            .replace
            .as_deref()
            .or(e.markdown.as_deref())
            .or(e.html.as_deref())
            .or(e.form.as_deref())
            .or(e.image_path.as_deref())
            .unwrap_or("");
        let text = if preserve_newlines {
            desc.to_string()
        } else {
            desc.replace('\n', " ")
        };
        for trigger in plain_triggers(item) {
            if only_triggers {
                println!("{trigger}");
            } else if let Some(label) = &e.label {
                println!("{trigger} - {text} - {label}");
            } else {
                println!("{trigger} - {text}");
            }
        }
    }
}

pub fn print_matches_as_plain(
    match_list: &[&Match],
    only_triggers: bool,
    preserve_newlines: bool,
) -> Result<()> {
    for m in match_list {
        let triggers = match &m.cause {
            MatchCause::None => vec!["(none)".to_string()],
            MatchCause::Trigger(trigger_cause) => trigger_cause.triggers.clone(),
            MatchCause::Regex(regex_cause) => vec![regex_cause.regex.clone()],
        };

        for trigger in triggers {
            if only_triggers {
                println!("{trigger}");
            } else {
                let description = m.description();
                if let Some(label) = &m.label {
                    if preserve_newlines {
                        println!("{trigger} - {description} - {label}");
                    } else {
                        println!(
                            "{} - {} - {}",
                            trigger,
                            description.replace('\n', " "),
                            label
                        );
                    }
                } else if preserve_newlines {
                    println!("{trigger} - {description}");
                } else {
                    println!("{} - {}", trigger, description.replace('\n', " "));
                }
            }
        }
    }

    Ok(())
}

#[derive(Debug, Serialize)]
struct JsonMatchEntry {
    triggers: Vec<String>,
    replace: String,
    label: Option<String>,
}

pub fn print_matches_as_json(match_list: &[&Match]) -> Result<()> {
    let mut entries = Vec::new();
    for m in match_list {
        let triggers = match &m.cause {
            MatchCause::None => vec!["(none)".to_string()],
            MatchCause::Trigger(trigger_cause) => trigger_cause.triggers.clone(),
            MatchCause::Regex(regex_cause) => vec![regex_cause.regex.clone()],
        };

        let replace = match &m.effect {
            espanso_config::matches::MatchEffect::Text(text_effect) => text_effect.replace.clone(),
            espanso_config::matches::MatchEffect::Image(image_effect) => image_effect.path.clone(),
            espanso_config::matches::MatchEffect::None => String::new(),
        };

        entries.push(JsonMatchEntry {
            triggers,
            replace,
            label: m.label.clone(),
        });
    }

    let json = serde_json::to_string_pretty(&entries)?;

    println!("{json}");

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use espanso_config::edit::file_rev;
    use tempdir::TempDir;

    #[test]
    fn collect_match_file_returns_protocol_json_for_user_and_package_files() {
        let dir = TempDir::new("cli_match_list_file").unwrap();
        let config = dir.path().join("config_root");
        let packages = config.join("match").join("packages");
        let paths = Paths {
            config,
            runtime: dir.path().join("runtime"),
            packages,
            is_portable_mode: false,
        };
        let base = paths.config.join("match").join("base.yml");
        std::fs::create_dir_all(base.parent().unwrap()).unwrap();
        let yaml = "# Comment\nmatches:\n  - label: \"Greet\"\n    trigger: \":hi\"\n    replace: \"hello\"\n    word: true\n  - form: \"Hi [[name]]\"\n    form_fields:\n      name:\n        multiline: false\n    vars:\n      - name: x\n        type: echo\n        params:\n          echo: ok\n";
        std::fs::write(&base, yaml).unwrap();

        let out = collect_match_file(&paths, "base.yml").unwrap();
        let json = serde_json::to_value(&out).unwrap();
        assert_eq!(json["protocol_version"], 1);
        assert_eq!(json["file"], base.to_string_lossy().as_ref());
        assert_eq!(json["rev"], file_rev(yaml.as_bytes()));
        assert_eq!(json["readonly"], false);
        assert_eq!(json["matches"][0]["index"], 0);
        assert_eq!(json["matches"][0]["trigger"], ":hi");
        assert_eq!(json["matches"][0]["word"], true);
        assert!(json["matches"][0].get("regex").is_none());
        assert_eq!(
            json["matches"][0]["raw_yaml"],
            "label: \"Greet\"\ntrigger: \":hi\"\nreplace: \"hello\"\nword: true"
        );
        assert_eq!(json["matches"][1]["vars"][0]["params"]["echo"], "ok");

        let out_abs = collect_match_file(&paths, base.to_str().unwrap()).unwrap();
        assert_eq!((out_abs.file, out_abs.rev), (base, out.rev));

        let pkg = paths.packages.join("demo").join("package.yml");
        std::fs::create_dir_all(pkg.parent().unwrap()).unwrap();
        std::fs::write(
            &pkg,
            "matches:\n  - trigger: \":pkg\"\n    replace: \"p\"\n",
        )
        .unwrap();
        let out_pkg = collect_match_file(&paths, pkg.to_str().unwrap()).unwrap();
        assert!(out_pkg.readonly && out_pkg.matches.len() == 1);
        assert!(
            collect_match_file(&paths, "packages/demo/package.yml")
                .unwrap()
                .readonly
        );

        let blank_file = paths.config.join("match/blank.yml");
        std::fs::write(
            &blank_file,
            "matches:\n  - trigger: \"   \"\n    regex: \":n\\\\d+\"\n    replace: x\n",
        )
        .unwrap();
        let blank_out = collect_match_file(&paths, "blank.yml").unwrap();
        assert_eq!(plain_triggers(&blank_out.matches[0]), vec![":n\\d+"]);
    }
}
