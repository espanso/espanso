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

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use walkdir::WalkDir;

use super::{validate_yaml_str, ConfigEditError, FileKind, YAMLMatchGroup};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchFileSummary {
    pub path: PathBuf,
    pub name: String,
    pub is_package: bool,
    pub match_count: usize,
    pub parse_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigFileSummary {
    pub path: PathBuf,
    pub name: String,
    pub is_default: bool,
    pub parse_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriggerConflict {
    pub trigger: String,
    pub locations: Vec<PathBuf>,
}

struct ScannedMatchFile {
    summary: MatchFileSummary,
    group: Option<YAMLMatchGroup>,
}

fn scan_match_files(config_dir: &Path) -> Vec<ScannedMatchFile> {
    let match_dir = config_dir.join("match");
    if !match_dir.is_dir() {
        return Vec::new();
    }

    let packages_dir = match_dir.join("packages");
    let mut results = Vec::new();

    let walker = WalkDir::new(&match_dir)
        .sort_by(|a, b| a.file_name().cmp(b.file_name()))
        .into_iter()
        .filter_entry(|entry| {
            entry.depth() == 0 || !entry.file_name().to_string_lossy().starts_with('.')
        });

    for entry in walker.flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if !is_yaml_extension(path) {
            continue;
        }

        let is_package = path.starts_with(&packages_dir);
        if is_package
            && path.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                n.eq_ignore_ascii_case("_manifest.yml") || n.eq_ignore_ascii_case("_manifest.yaml")
            })
        {
            continue;
        }

        let name = path
            .strip_prefix(&match_dir)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");

        let (match_count, parse_error, group) = match std::fs::read_to_string(path) {
            Ok(content) => match YAMLMatchGroup::parse_from_str(&content) {
                Ok(parsed) => {
                    let count = parsed.matches.as_ref().map_or(0, Vec::len);
                    (count, None, Some(parsed))
                }
                Err(err) => (0, Some(err.to_string()), None),
            },
            Err(err) => (0, Some(err.to_string()), None),
        };

        results.push(ScannedMatchFile {
            summary: MatchFileSummary {
                path: path.to_path_buf(),
                name,
                is_package,
                match_count,
                parse_error,
            },
            group,
        });
    }

    results
}

/// List all YAML match files under `<config_dir>/match/`.
pub fn list_match_files(config_dir: &Path) -> Vec<MatchFileSummary> {
    scan_match_files(config_dir)
        .into_iter()
        .map(|scanned| scanned.summary)
        .collect()
}

/// List all YAML config files under `<config_dir>/config/`.
pub fn list_config_files(config_dir: &Path) -> Vec<ConfigFileSummary> {
    let cfg_dir = config_dir.join("config");
    if !cfg_dir.is_dir() {
        return Vec::new();
    }

    let Ok(entries) = std::fs::read_dir(&cfg_dir) else {
        return Vec::new();
    };

    let mut summaries = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() || !is_yaml_extension(&path) {
            continue;
        }
        let Some(file_name) = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(ToString::to_string)
        else {
            continue;
        };
        if file_name.starts_with('.') {
            continue;
        }

        let is_default = file_name.eq_ignore_ascii_case("default.yml")
            || file_name.eq_ignore_ascii_case("default.yaml");

        let parse_error = match std::fs::read_to_string(&path) {
            Ok(content) => match validate_yaml_str(FileKind::Config, &content) {
                Ok(()) => None,
                Err(err) => Some(err.to_string()),
            },
            Err(err) => Some(err.to_string()),
        };

        summaries.push(ConfigFileSummary {
            path,
            name: file_name,
            is_default,
            parse_error,
        });
    }

    summaries.sort_by(|a, b| {
        b.is_default
            .cmp(&a.is_default)
            .then_with(|| a.name.cmp(&b.name))
    });

    summaries
}

/// Detect duplicate trigger strings across match files under `<config_dir>/match/`.
pub fn detect_trigger_conflicts(config_dir: &Path) -> Vec<TriggerConflict> {
    let mut occurrences: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();

    for scanned in scan_match_files(config_dir) {
        let Some(group) = scanned.group else {
            continue;
        };
        for m in group.matches.unwrap_or_default() {
            let per_match_triggers: BTreeSet<&str> = m
                .all_triggers()
                .into_iter()
                .filter(|t| !t.trim().is_empty())
                .collect();

            for trigger in per_match_triggers {
                occurrences
                    .entry(trigger.to_string())
                    .or_default()
                    .push(scanned.summary.path.clone());
            }
        }
    }

    occurrences
        .into_iter()
        .filter_map(|(trigger, mut locations)| {
            if locations.len() > 1 {
                locations.sort();
                Some(TriggerConflict { trigger, locations })
            } else {
                None
            }
        })
        .collect()
}

/// Resolve a match file target strictly under `<config_dir>/match/`.
///
/// Handles `None` / `"base"` -> `<config_dir>/match/base.yml`, strips an optional
/// leading `match/` prefix, rejects `"default"`, `config/...`, empty strings, `.`,
/// `..`, and absolute/drive/UNC paths, and appends `.yml` if the extension is not
/// already `.yml` or `.yaml`.
pub fn resolve_match_path(
    config_dir: &Path,
    target: Option<&str>,
) -> Result<PathBuf, ConfigEditError> {
    let match_dir = config_dir.join("match");
    let Some(raw) = target else {
        return Ok(match_dir.join("base.yml"));
    };

    if raw.trim().is_empty() {
        return Err(ConfigEditError::ValidationFailed(
            "match file target cannot be empty".to_string(),
        ));
    }

    if is_absolute_or_rooted(raw) {
        return Err(ConfigEditError::ValidationFailed(format!(
            "match file target '{raw}' must be a relative path within match/"
        )));
    }

    let segments: Vec<&str> = raw.split(['/', '\\']).collect();
    if segments
        .iter()
        .any(|s| s.is_empty() || *s == "." || *s == "..")
    {
        return Err(ConfigEditError::ValidationFailed(format!(
            "match file target '{raw}' contains invalid path segments"
        )));
    }

    if segments.len() == 1 && segments[0].eq_ignore_ascii_case("default") {
        return Err(ConfigEditError::ValidationFailed(format!(
            "target '{raw}' refers to a config file, not a match file"
        )));
    }

    if segments[0].eq_ignore_ascii_case("config") {
        return Err(ConfigEditError::ValidationFailed(format!(
            "target '{raw}' is inside the config directory, not a match file"
        )));
    }

    let rel_segments = if segments.len() > 1 && segments[0] == "match" {
        &segments[1..]
    } else {
        &segments[..]
    };

    if rel_segments.len() == 1 && rel_segments[0] == "base" {
        return Ok(match_dir.join("base.yml"));
    }

    let mut rel_path = PathBuf::new();
    for seg in &rel_segments[..rel_segments.len() - 1] {
        rel_path.push(seg);
    }
    let file_seg = rel_segments[rel_segments.len() - 1];
    let has_yaml_ext = Path::new(file_seg)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("yml") || e.eq_ignore_ascii_case("yaml"));
    if has_yaml_ext {
        rel_path.push(file_seg);
    } else {
        rel_path.push(format!("{file_seg}.yml"));
    }

    Ok(match_dir.join(rel_path))
}

fn is_absolute_or_rooted(target_name: &str) -> bool {
    let target_path = Path::new(target_name);
    if target_path.is_absolute()
        || target_path.has_root()
        || target_path
            .components()
            .any(|c| matches!(c, Component::Prefix(_) | Component::RootDir))
    {
        return true;
    }

    let bytes = target_name.as_bytes();
    let has_drive_prefix = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    let has_unc_prefix = target_name.starts_with(r"\\") || target_name.starts_with("//");
    has_drive_prefix || has_unc_prefix
}

fn is_yaml_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("yml") || ext.eq_ignore_ascii_case("yaml"))
}

#[cfg(test)]
mod tests {
    use super::{detect_trigger_conflicts, list_match_files, resolve_match_path};
    use crate::util::tests::use_test_directory;
    use std::path::Path;

    #[test]
    fn detect_trigger_conflicts_across_files_and_packages() {
        use_test_directory(|base, match_dir, _| {
            let pkg_dir = match_dir.join("packages").join("emoji");
            std::fs::create_dir_all(&pkg_dir).unwrap();
            std::fs::write(
                pkg_dir.join("_manifest.yml"),
                "name: emoji\nversion: 0.1.0\n",
            )
            .unwrap();
            let pkg_file = pkg_dir.join("package.yml");
            std::fs::write(
                &pkg_file,
                "matches:\n  - trigger: \":smile\"\n    replace: \"😄\"\n",
            )
            .unwrap();

            let base_yml = match_dir.join("base.yml");
            std::fs::write(
                &base_yml,
                "matches:\n  - trigger: \":smile\"\n    replace: \":)\"\n  - trigger: \":unique\"\n    replace: \"ok\"\n",
            )
            .unwrap();

            let files = list_match_files(base);
            assert_eq!(files.len(), 2);
            assert!(files
                .iter()
                .any(|f| f.is_package && f.name == "packages/emoji/package.yml"));
            assert!(!files.iter().any(|f| f.name.contains("_manifest")));

            let conflicts = detect_trigger_conflicts(base);
            assert_eq!(conflicts.len(), 1);
            assert_eq!(conflicts[0].trigger, ":smile");
            assert_eq!(conflicts[0].locations.len(), 2);
        });
    }

    #[test]
    fn resolve_match_path_enforces_match_dir_and_rejects_escapes() {
        let cfg = Path::new("/tmp/espanso");
        assert_eq!(
            resolve_match_path(cfg, None).unwrap(),
            cfg.join("match").join("base.yml")
        );
        assert_eq!(
            resolve_match_path(cfg, Some("base")).unwrap(),
            cfg.join("match").join("base.yml")
        );
        assert_eq!(
            resolve_match_path(cfg, Some("custom.yml")).unwrap(),
            cfg.join("match").join("custom.yml")
        );
        assert_eq!(
            resolve_match_path(cfg, Some("match/sub/foo.yaml")).unwrap(),
            cfg.join("match").join("sub").join("foo.yaml")
        );

        for invalid in [
            "",
            "   ",
            ".",
            "..",
            "../outside.yml",
            "match/..",
            "match/",
            "default",
            "config/default.yml",
            "/etc/passwd.yml",
            r"C:\foo.yml",
            r"\\server\share\foo.yml",
        ] {
            assert!(
                resolve_match_path(cfg, Some(invalid)).is_err(),
                "expected error for {invalid:?}"
            );
        }
    }
}
