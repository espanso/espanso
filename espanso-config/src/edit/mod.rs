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

use regex::Regex;
use thiserror::Error;

use crate::config::parse::yaml::YAMLConfig;
use crate::matches::group::loader::yaml::{try_convert_into_match, try_convert_into_variable};

pub use crate::matches::group::loader::yaml::parse::{YAMLMatch, YAMLMatchGroup, YAMLVariable};

pub mod atomic;
mod catalog;
pub mod yaml_patch;

pub use catalog::{
    detect_trigger_conflicts, list_config_files, list_match_files, resolve_match_path,
    ConfigFileSummary, MatchFileSummary, TriggerConflict,
};

#[derive(Error, Debug)]
pub enum ConfigEditError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("validation failed: {0}")]
    ValidationFailed(String),

    #[error("match index {index} out of bounds (file has {count} matches)")]
    MatchIndexOutOfBounds { index: usize, count: usize },

    #[error("unsupported YAML structure: {0}")]
    UnsupportedStructure(String),

    #[error("parse error: {0}")]
    ParseError(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Match,
    Config,
}

#[derive(Debug, Clone)]
pub struct MatchEntryRef {
    pub file: PathBuf,
    pub index: usize,
    pub line_start: usize,
    pub line_end: usize,
    pub raw_yaml: String,
    pub parsed: YAMLMatch,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditSummary {
    pub path: PathBuf,
    pub match_count: usize,
}

/// Load and parse all match entries from a YAML match file, pairing each entry
/// with its 0-based line span `[line_start, line_end)`.
pub fn load_match_entries(path: &Path) -> Result<Vec<MatchEntryRef>, ConfigEditError> {
    let content = std::fs::read_to_string(path)?;
    let spans = yaml_patch::scan_match_spans(&content)?;
    let group = YAMLMatchGroup::parse_from_str(&content)
        .map_err(|err| ConfigEditError::ParseError(err.to_string()))?;
    let parsed_matches = group.matches.unwrap_or_default();

    if spans.len() != parsed_matches.len() {
        return Err(ConfigEditError::UnsupportedStructure(format!(
            "line-span count ({}) does not match parsed match count ({})",
            spans.len(),
            parsed_matches.len()
        )));
    }

    Ok(spans
        .into_iter()
        .zip(parsed_matches)
        .map(|(span, parsed)| MatchEntryRef {
            file: path.to_path_buf(),
            index: span.index,
            line_start: span.line_start,
            line_end: span.line_end,
            raw_yaml: span.raw_yaml,
            parsed,
        })
        .collect())
}

fn edit_match_file<F>(
    path: &Path,
    allow_missing: bool,
    expected_after: impl FnOnce(usize) -> usize,
    patch: F,
) -> Result<EditSummary, ConfigEditError>
where
    F: FnOnce(&str) -> Result<String, ConfigEditError>,
{
    let (existing, before_count) = if allow_missing && !path.exists() {
        (String::new(), 0)
    } else {
        let content = std::fs::read_to_string(path)?;
        let before_spans = yaml_patch::scan_match_spans(&content)?;
        let parsed_before = YAMLMatchGroup::parse_from_str(&content)
            .map_err(|err| ConfigEditError::ParseError(err.to_string()))?
            .matches
            .unwrap_or_default();
        if before_spans.len() != parsed_before.len() {
            return Err(ConfigEditError::UnsupportedStructure(format!(
                "line-span count ({}) does not match parsed match count ({})",
                before_spans.len(),
                parsed_before.len()
            )));
        }
        (content, parsed_before.len())
    };

    let updated = patch(&existing)?;
    let expected_count = expected_after(before_count);

    atomic::write_validated_atomic(path, &updated, |candidate| {
        validate_yaml_str(FileKind::Match, candidate)?;
        let after_parsed_count = YAMLMatchGroup::parse_from_str(candidate)
            .map_err(|err| ConfigEditError::ValidationFailed(err.to_string()))?
            .matches
            .map_or(0, |m| m.len());
        if after_parsed_count != expected_count {
            return Err(ConfigEditError::ValidationFailed(format!(
                "edited match count ({after_parsed_count}) does not match expected ({expected_count})"
            )));
        }
        let after_span_count = yaml_patch::scan_match_spans(candidate)
            .map_err(|err| ConfigEditError::ValidationFailed(err.to_string()))?
            .len();
        if after_span_count != expected_count {
            return Err(ConfigEditError::ValidationFailed(format!(
                "edited line-span count ({after_span_count}) does not match expected ({expected_count})"
            )));
        }
        Ok(())
    })?;

    Ok(EditSummary {
        path: path.to_path_buf(),
        match_count: expected_count,
    })
}

/// Append a match entry to a YAML match file, preserving existing comments and formatting.
pub fn add_match(path: &Path, entry: &YAMLMatch) -> Result<EditSummary, ConfigEditError> {
    edit_match_file(
        path,
        true,
        |before| before + 1,
        |existing| yaml_patch::patch_add_match(existing, entry),
    )
}

/// Update the match entry at `index` in `path`, preserving surrounding comments and matches.
pub fn update_match(
    path: &Path,
    index: usize,
    entry: &YAMLMatch,
) -> Result<EditSummary, ConfigEditError> {
    edit_match_file(
        path,
        false,
        |before| before,
        |existing| yaml_patch::patch_update_match(existing, index, entry),
    )
}

/// Remove the match entry at `index` from `path`, preserving neighboring comments.
pub fn remove_match(path: &Path, index: usize) -> Result<EditSummary, ConfigEditError> {
    remove_matches(path, &[index])
}

/// Remove multiple match entries from `path` in a single atomic write.
pub fn remove_matches(path: &Path, indices: &[usize]) -> Result<EditSummary, ConfigEditError> {
    let mut unique = indices.to_vec();
    unique.sort_unstable();
    unique.dedup();
    let unique_count = unique.len();

    edit_match_file(
        path,
        false,
        |before| before.saturating_sub(unique_count),
        |existing| yaml_patch::patch_remove_matches(existing, &unique),
    )
}

/// Set or unset a top-level configuration key in `path`, preserving comments and other keys.
pub fn set_config_key(
    path: &Path,
    key: &str,
    value: Option<&serde_norway::Value>,
) -> Result<(), ConfigEditError> {
    let existing = if path.exists() {
        std::fs::read_to_string(path)?
    } else {
        String::new()
    };

    let updated = yaml_patch::patch_config_key(&existing, key, value)?;
    atomic::write_validated_atomic(path, &updated, |candidate| {
        validate_yaml_str(FileKind::Config, candidate)
    })
}

/// Validate and atomically save raw YAML content to `path`.
pub fn save_raw_yaml(path: &Path, kind: FileKind, content: &str) -> Result<(), ConfigEditError> {
    atomic::write_validated_atomic(path, content, |candidate| {
        validate_yaml_str(kind, candidate)
    })
}

/// Validate a YAML string according to `kind` (`Match` or `Config`).
pub fn validate_yaml_str(kind: FileKind, content: &str) -> Result<(), ConfigEditError> {
    match kind {
        FileKind::Match => {
            let group = YAMLMatchGroup::parse_from_str(content)
                .map_err(|err| ConfigEditError::ValidationFailed(err.to_string()))?;
            for global_var in group.global_vars.unwrap_or_default() {
                try_convert_into_variable(global_var, false)
                    .map_err(|err| ConfigEditError::ValidationFailed(err.to_string()))?;
            }
            for m in group.matches.unwrap_or_default() {
                if let Some(pattern) = m.regex.as_deref() {
                    Regex::new(pattern).map_err(|err| {
                        ConfigEditError::ValidationFailed(format!("invalid match regex: {err}"))
                    })?;
                }
                if let Some(mode) = m.force_mode.as_deref() {
                    if !matches!(mode.to_ascii_lowercase().as_str(), "clipboard" | "keys") {
                        return Err(ConfigEditError::ValidationFailed(format!(
                            "invalid force_mode '{mode}': expected 'clipboard' or 'keys'"
                        )));
                    }
                }
                if let Some(style) = m.uppercase_style.as_deref() {
                    if !matches!(
                        style.to_ascii_lowercase().as_str(),
                        "uppercase" | "capitalize" | "capitalize_words"
                    ) {
                        return Err(ConfigEditError::ValidationFailed(format!(
                            "invalid uppercase_style '{style}': expected 'uppercase', 'capitalize', or 'capitalize_words'"
                        )));
                    }
                }
                try_convert_into_match(m, false)
                    .map_err(|err| ConfigEditError::ValidationFailed(err.to_string()))?;
            }
        }
        FileKind::Config => {
            let yaml_cfg = YAMLConfig::parse_from_str(content)
                .map_err(|err| ConfigEditError::ValidationFailed(err.to_string()))?;
            for pattern in [
                yaml_cfg.filter_title.as_deref(),
                yaml_cfg.filter_class.as_deref(),
                yaml_cfg.filter_exec.as_deref(),
            ]
            .into_iter()
            .flatten()
            {
                Regex::new(pattern).map_err(|err| {
                    ConfigEditError::ValidationFailed(format!("invalid filter regex: {err}"))
                })?;
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        add_match, list_config_files, list_match_files, load_match_entries, remove_match,
        remove_matches, save_raw_yaml, set_config_key, update_match, validate_yaml_str,
        ConfigEditError, FileKind, YAMLMatch,
    };
    use crate::util::tests::use_test_directory;

    fn simple_match(trigger: &str, replace: &str) -> YAMLMatch {
        YAMLMatch {
            trigger: Some(trigger.to_string()),
            replace: Some(replace.to_string()),
            ..Default::default()
        }
    }

    #[test]
    fn round_trip_add_load_update_remove_on_disk() {
        use_test_directory(|base, match_dir, config_dir| {
            let base_yml = match_dir.join("base.yml");
            std::fs::write(
                &base_yml,
                "# Base matches\nmatches:\n  - trigger: \":hi\"\n    replace: \"hello\"\n",
            )
            .unwrap();
            std::fs::write(config_dir.join("default.yml"), "enable: true\n").unwrap();

            let summary = add_match(&base_yml, &simple_match(":->", "arrow")).unwrap();
            assert_eq!(summary.match_count, 2);

            let entries = load_match_entries(&base_yml).unwrap();
            assert_eq!(entries.len(), 2);
            assert_eq!(entries[1].parsed.trigger.as_deref(), Some(":->"));

            let summary = update_match(&base_yml, 0, &simple_match(":hi", "hi there")).unwrap();
            assert_eq!(summary.match_count, 2);

            let summary = remove_match(&base_yml, 0).unwrap();
            assert_eq!(summary.match_count, 1);

            let entries = load_match_entries(&base_yml).unwrap();
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].parsed.trigger.as_deref(), Some(":->"));

            let files = list_match_files(base);
            assert_eq!(files.len(), 1);
            assert_eq!(files[0].match_count, 1);
            assert!(!files[0].is_package);
        });
    }

    #[test]
    fn save_raw_yaml_rejects_invalid_without_touching_disk() {
        use_test_directory(|_, match_dir, config_dir| {
            let base_yml = match_dir.join("base.yml");
            let original = "matches:\n  - trigger: \":a\"\n    replace: \"b\"\n";
            std::fs::write(&base_yml, original).unwrap();

            let err = save_raw_yaml(&base_yml, FileKind::Match, "matches: [unclosed").unwrap_err();
            assert!(matches!(err, ConfigEditError::ValidationFailed(_)));
            assert_eq!(std::fs::read_to_string(&base_yml).unwrap(), original);

            let default_yml = config_dir.join("default.yml");
            std::fs::write(&default_yml, "enable: true\n").unwrap();
            let err = save_raw_yaml(&default_yml, FileKind::Config, "filter_title: \"[invalid\"")
                .unwrap_err();
            assert!(matches!(err, ConfigEditError::ValidationFailed(_)));
            assert_eq!(
                std::fs::read_to_string(&default_yml).unwrap(),
                "enable: true\n"
            );
        });
    }

    #[test]
    fn add_match_and_save_raw_yaml_reject_invalid_regex_without_touching_disk() {
        use_test_directory(|_, match_dir, _| {
            let base_yml = match_dir.join("base.yml");
            let original = "matches:\n  - trigger: \":a\"\n    replace: \"b\"\n";
            std::fs::write(&base_yml, original).unwrap();

            let mut invalid_regex_match = simple_match(":bad", "nope");
            invalid_regex_match.trigger = None;
            invalid_regex_match.regex = Some("[unclosed".to_string());

            let err = add_match(&base_yml, &invalid_regex_match).unwrap_err();
            assert!(matches!(
                err,
                ConfigEditError::ValidationFailed(ref msg) if msg.contains("invalid match regex")
            ));
            assert_eq!(std::fs::read_to_string(&base_yml).unwrap(), original);

            let raw_invalid = "matches:\n  - regex: \"[unclosed\"\n    replace: \"b\"\n";
            let err = save_raw_yaml(&base_yml, FileKind::Match, raw_invalid).unwrap_err();
            assert!(matches!(
                err,
                ConfigEditError::ValidationFailed(ref msg) if msg.contains("invalid match regex")
            ));
            assert_eq!(std::fs::read_to_string(&base_yml).unwrap(), original);
        });
    }

    #[test]
    fn set_config_key_and_list_config_files_work() {
        use_test_directory(|base, _, config_dir| {
            let default_yml = config_dir.join("default.yml");
            std::fs::write(&default_yml, "# Default\nenable: true\n").unwrap();
            let app_yml = config_dir.join("vscode.yml");
            std::fs::write(&app_yml, "filter_class: \"Code\"\nenable: false\n").unwrap();

            set_config_key(
                &default_yml,
                "backend",
                Some(&serde_norway::Value::String("clipboard".to_string())),
            )
            .unwrap();
            let content = std::fs::read_to_string(&default_yml).unwrap();
            assert!(content.contains("# Default\nenable: true\nbackend: clipboard\n"));

            set_config_key(&default_yml, "enable", None).unwrap();
            let content = std::fs::read_to_string(&default_yml).unwrap();
            assert!(!content.contains("enable:"));
            assert!(content.contains("backend: clipboard"));

            let configs = list_config_files(base);
            assert_eq!(configs.len(), 2);
            assert!(configs[0].is_default);
            assert_eq!(configs[0].name, "default.yml");
            assert!(!configs[1].is_default);
            assert_eq!(configs[1].name, "vscode.yml");
        });
    }

    #[test]
    fn load_lenient_flow_triggers_and_out_of_bounds_errors() {
        use_test_directory(|_, match_dir, _| {
            let base_yml = match_dir.join("base.yml");
            std::fs::write(
                &base_yml,
                "matches:\n  - triggers: [:->,:>-]\n    replace: smile\n",
            )
            .unwrap();

            let entries = load_match_entries(&base_yml).unwrap();
            assert_eq!(entries.len(), 1);
            assert_eq!(
                entries[0].parsed.triggers,
                Some(vec![":->".to_string(), ":>-".to_string()])
            );

            let err = update_match(&base_yml, 3, &simple_match(":x", "y")).unwrap_err();
            assert!(matches!(
                err,
                ConfigEditError::MatchIndexOutOfBounds { index: 3, count: 1 }
            ));

            let err = remove_match(&base_yml, 1).unwrap_err();
            assert!(matches!(
                err,
                ConfigEditError::MatchIndexOutOfBounds { index: 1, count: 1 }
            ));
        });
    }

    #[test]
    fn remove_matches_atomic_and_validate_semantic_match_errors() {
        use_test_directory(|_, match_dir, _| {
            let base_yml = match_dir.join("base.yml");
            std::fs::write(
                &base_yml,
                "matches:\n  - trigger: \":a\"\n    replace: \"1\"\n  - trigger: \":b\"\n    replace: \"2\"\n  - trigger: \":c\"\n    replace: \"3\"\n",
            )
            .unwrap();

            let summary = remove_matches(&base_yml, &[0, 2]).unwrap();
            assert_eq!(summary.match_count, 1);
            let entries = load_match_entries(&base_yml).unwrap();
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].parsed.trigger.as_deref(), Some(":b"));

            for invalid in [
                "matches:\n  - trigger: \":no_effect\"\n",
                "matches:\n  - trigger: \":bad_mode\"\n    replace: ok\n    force_mode: magic\n",
                "matches:\n  - trigger: \":bad_style\"\n    replace: ok\n    propagate_case: true\n    uppercase_style: shouting\n",
                "matches:\n  - trigger: \":bad_var\"\n    replace: \"{{x}}\"\n    vars:\n      - name: x\n        type: echo\n        params:\n          123: bad_int_key\n",
                "matches:\n  - trigger: \":bad_form\"\n    form: \"[[x]]\"\n    form_fields:\n      123:\n        multiline: true\n",
            ] {
                let err = validate_yaml_str(FileKind::Match, invalid).unwrap_err();
                let msg = err.to_string();
                assert!(
                    !msg.starts_with("validation failed: validation failed:"),
                    "double-wrapped error: {msg}"
                );
            }
        });
    }
}
