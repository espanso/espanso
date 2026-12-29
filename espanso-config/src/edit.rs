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

use std::fmt::Write as _;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::str::FromStr;

use anyhow::{anyhow, bail, ensure, Context, Result};
use regex::Regex;
use serde::Serialize;
use sha2::{Digest, Sha256};
use thiserror::Error;
use yaml_edit::{AsYaml, Document, Mapping, ScalarValue, Sequence, SyntaxKind, YamlFile, YamlNode};

use crate::matches::group::loader::yaml::parse::{YAMLMatch, YAMLMatchGroup};
use crate::util::is_yaml_empty;

#[derive(Debug, Clone, Default)]
pub struct NewMatch {
    pub label: Option<String>,
    pub triggers: Vec<String>,
    pub regex: Option<String>,
    pub replace: String,
    pub word: bool,
    pub propagate_case: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct InspectedMatch {
    pub index: usize,
    #[serde(flatten)]
    pub entry: YAMLMatch,
    pub raw_yaml: String,
}

#[derive(Debug, Clone)]
pub struct InspectedMatchFile {
    pub rev: String,
    pub matches: Vec<InspectedMatch>,
}

#[derive(Debug, Error)]
#[error("the file rev doesn't match (expected '{expected}', actual '{actual}'); are you sure you are reading the updated file?")]
pub struct RevConflictError {
    pub expected: String,
    pub actual: String,
}

#[must_use]
pub fn file_rev(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity("sha256:".len() + digest.len() * 2);
    out.push_str("sha256:");
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

pub fn inspect_match_file(path: &Path) -> Result<InspectedMatchFile> {
    let bytes = fs::read(path).with_context(|| format!("failed to read {}", path.display()))?;
    let rev = file_rev(&bytes);
    let raw = String::from_utf8(bytes)
        .with_context(|| format!("{} is not valid UTF-8", path.display()))?;
    let body = raw.strip_prefix('\u{FEFF}').unwrap_or(&raw);

    let parsed = YAMLMatchGroup::parse_from_str(body)
        .with_context(|| format!("failed to parse {}", path.display()))?
        .matches
        .unwrap_or_default();
    if parsed.is_empty() {
        return Ok(InspectedMatchFile {
            rev,
            matches: Vec::new(),
        });
    }

    let file = YamlFile::from_str(body).map_err(|e| anyhow!("{}: {}", path.display(), e))?;
    let doc = file.document().context("missing YAML document")?;
    let seq = doc
        .get_sequence("matches")
        .context("missing 'matches' sequence")?;
    ensure!(seq.len() == parsed.len(), "sequence length mismatch");

    let matches = parsed
        .into_iter()
        .enumerate()
        .map(|(index, entry)| {
            let node = seq.get(index).context("missing match entry")?;
            let raw_yaml = extract_raw_yaml(body, &node);
            Ok(InspectedMatch {
                index,
                entry,
                raw_yaml,
            })
        })
        .collect::<Result<Vec<_>>>()?;

    Ok(InspectedMatchFile { rev, matches })
}

fn extract_raw_yaml(body: &str, node: &YamlNode) -> String {
    let text = node.to_string();
    let start = node
        .as_node()
        .map_or(0, |n| usize::from(n.text_range().start()));
    let line_start = body[..start].rfind('\n').map_or(0, |i| i + 1);
    let prefix = &body[line_start..start];
    let indent = if prefix.bytes().all(|b| matches!(b, b' ' | b'\t' | b'-')) {
        prefix.chars().count()
    } else {
        0
    };

    let mut lines = text.split('\n');
    let mut out = String::with_capacity(text.len());
    if let Some(first) = lines.next() {
        out.push_str(first.trim_end_matches('\r'));
    }
    for line in lines {
        let line = line.trim_end_matches('\r');
        let spaces = line.bytes().take_while(|&b| b == b' ').count();
        out.push('\n');
        out.push_str(&line[spaces.min(indent)..]);
    }
    out.strip_suffix('\n').unwrap_or(&out).to_string()
}

pub fn add_match(path: &Path, entry: &NewMatch, force: bool) -> Result<()> {
    validate_new_match(entry)?;
    let (has_bom, original) = read_yaml(path, true)?;
    let body = original.as_str();
    if !force && !is_yaml_empty(body) {
        check_duplicates(path, body, entry)?;
    }
    let item = build_match_mapping(entry);

    let updated = if is_yaml_empty(body) {
        let doc = Document::new_mapping();
        doc.set("matches", single_seq(item));
        match body {
            "" => doc.to_string(),
            s if s.ends_with('\n') => format!("{s}{doc}"),
            s => format!("{s}\n{doc}"),
        }
    } else {
        let doc = Document::from_str(body).map_err(|e| anyhow!("{}: {e}", path.display()))?;
        let root = doc
            .as_mapping()
            .with_context(|| format!("expected YAML mapping in {}", path.display()))?;
        match root.get("matches") {
            Some(n)
                if n.as_sequence()
                    .is_some_and(|s| !(s.is_empty() && s.is_flow_style())) =>
            {
                n.as_sequence().unwrap().push(item);
            }
            Some(n) if n.as_sequence().is_none() && !is_null_node(&n) => {
                bail!("'matches' is not a sequence in {}", path.display());
            }
            _ => {
                root.set("matches", single_seq(item));
            }
        }
        doc.to_string()
    };

    validate_and_write(path, has_bom, updated)
}

pub fn remove_matches(path: &Path, needle: &str, remove_all: bool) -> Result<usize> {
    remove_matches_with_rev(path, needle, remove_all, None)
}

pub fn remove_matches_with_rev(
    path: &Path,
    needle: &str,
    remove_all: bool,
    expected_rev: Option<&str>,
) -> Result<usize> {
    ensure!(!needle.is_empty(), "trigger cannot be empty");
    let (has_bom, original) = read_yaml_checked(path, false, expected_rev)?;
    let body = original.as_str();

    let matches = YAMLMatchGroup::parse_from_str(body)?
        .matches
        .unwrap_or_default();
    let indices: Vec<usize> = matches
        .iter()
        .enumerate()
        .filter(|(_, m)| {
            m.trigger.as_deref() == Some(needle)
                || m.regex.as_deref() == Some(needle)
                || m.triggers
                    .as_ref()
                    .is_some_and(|ts| ts.iter().any(|t| t == needle))
        })
        .map(|(i, _)| i)
        .collect();

    ensure!(!indices.is_empty(), "no match for '{needle}'");
    ensure!(
        indices.len() == 1 || remove_all,
        "found {} matches; pass --all",
        indices.len()
    );

    let file = YamlFile::from_str(body).map_err(|e| anyhow!("{}: {e}", path.display()))?;
    let doc = file.document().context("missing YAML document")?;
    let seq = doc
        .get_sequence("matches")
        .context("missing 'matches' sequence")?;
    ensure!(seq.len() == matches.len(), "sequence length mismatch");
    for &idx in indices.iter().rev() {
        remove_match_entry(&seq, idx, &matches[idx], needle)?;
    }

    validate_and_write(path, has_bom, file.to_string())?;
    Ok(indices.len())
}

pub fn remove_match_at(path: &Path, index: usize, expected_rev: &str) -> Result<()> {
    let (has_bom, original) = read_yaml_checked(path, false, Some(expected_rev))?;
    let body = original.as_str();

    let matches = YAMLMatchGroup::parse_from_str(body)
        .with_context(|| format!("failed to parse {}", path.display()))?
        .matches
        .unwrap_or_default();
    ensure!(
        index < matches.len(),
        "match index {} out of range ({} has {} match(es))",
        index,
        path.display(),
        matches.len()
    );

    let file = YamlFile::from_str(body).map_err(|e| anyhow!("{}: {e}", path.display()))?;
    let doc = file.document().context("missing YAML document")?;
    let seq = doc
        .get_sequence("matches")
        .context("missing 'matches' sequence")?;
    ensure!(seq.len() == matches.len(), "sequence length mismatch");
    let node = seq.get(index).context("missing match entry")?;
    ensure!(
        !entry_has_anchor(&node),
        "cannot remove anchored match entry at index {}",
        index
    );
    seq.remove(index);

    validate_and_write(path, has_bom, file.to_string())
}

fn entry_has_anchor(node: &YamlNode) -> bool {
    let root = node.as_node().map(|n| match n.parent() {
        Some(p) if p.kind() != SyntaxKind::SEQUENCE => p,
        _ => n.clone(),
    });
    root.is_some_and(|r| {
        r.descendants_with_tokens().any(|c| {
            c.kind() == SyntaxKind::ANCHOR
                && c.parent().map(|q| q.kind()) != Some(SyntaxKind::SCALAR)
        })
    })
}

fn remove_match_entry(seq: &Sequence, idx: usize, entry: &YAMLMatch, needle: &str) -> Result<()> {
    let direct_match =
        entry.trigger.as_deref() == Some(needle) || entry.regex.as_deref() == Some(needle);
    let Some(triggers) = entry.triggers.as_deref().filter(|_| !direct_match) else {
        seq.remove(idx);
        return Ok(());
    };

    let remove_positions: Vec<usize> = triggers
        .iter()
        .enumerate()
        .filter(|(_, t)| t.as_str() == needle)
        .map(|(i, _)| i)
        .collect();
    let remaining: Vec<&str> = triggers
        .iter()
        .filter(|t| t.as_str() != needle)
        .map(String::as_str)
        .collect();

    if remaining.is_empty() {
        seq.remove(idx);
        return Ok(());
    }

    let node = seq.get(idx).context("missing match entry")?;
    let map = node
        .as_mapping()
        .context("cannot edit trigger in non-mapping match entry")?;
    let triggers_entries: Vec<_> = map.find_all_entries_by_key("triggers").collect();
    ensure!(
        triggers_entries.len() == 1,
        "cannot edit match entry with missing or duplicate 'triggers' key"
    );
    let triggers_text = triggers_entries[0].to_string();
    ensure!(
        !yaml_edit::lex(&triggers_text)
            .iter()
            .any(|(kind, _)| *kind == SyntaxKind::ANCHOR),
        "cannot edit anchored 'triggers' field"
    );
    let triggers_seq = map
        .get_sequence("triggers")
        .context("cannot edit non-sequence 'triggers' field")?;
    ensure!(
        triggers_seq.len() == triggers.len(),
        "triggers sequence length mismatch"
    );

    if remaining.len() == 1 && !map.contains_key("trigger") {
        map.set("triggers", yaml_scalar(remaining[0]));
        ensure!(
            map.rename_key("triggers", "trigger"),
            "failed to rename 'triggers' to 'trigger'"
        );
    } else {
        for &pos in remove_positions.iter().rev() {
            triggers_seq.remove(pos);
        }
    }

    Ok(())
}

fn read_yaml(path: &Path, allow_missing: bool) -> Result<(bool, String)> {
    read_yaml_checked(path, allow_missing, None)
}

fn read_yaml_checked(
    path: &Path,
    allow_missing: bool,
    expected_rev: Option<&str>,
) -> Result<(bool, String)> {
    if allow_missing && !path.exists() {
        return Ok((false, String::new()));
    }
    let bytes = fs::read(path).with_context(|| format!("failed to read {}", path.display()))?;
    if let Some(rev) = expected_rev {
        verify_rev(&bytes, rev)?;
    }
    let raw = String::from_utf8(bytes)
        .with_context(|| format!("{} is not valid UTF-8", path.display()))?;
    Ok(match raw.strip_prefix('\u{FEFF}') {
        Some(rest) => (true, rest.to_string()),
        None => (false, raw),
    })
}

fn verify_rev(bytes: &[u8], expected: &str) -> Result<()> {
    let is_lower_hex = |s: &str| s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    let valid_shape = expected
        .split_once(':')
        .is_some_and(|(alg, digest)| match alg {
            "sha256" => digest.len() == 64 && is_lower_hex(digest),
            "" => false,
            _ => {
                !digest.is_empty()
                    && alg.bytes().all(|b| {
                        b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_'
                    })
                    && is_lower_hex(digest)
            }
        });
    ensure!(
        valid_shape,
        "invalid rev '{}': pass the 'rev' value returned by 'espanso match list -f <file> --json'",
        expected
    );
    let actual = file_rev(bytes);
    if expected != actual {
        return Err(RevConflictError {
            expected: expected.to_string(),
            actual,
        }
        .into());
    }
    Ok(())
}

fn single_seq(item: Mapping) -> Sequence {
    let seq = Sequence::new_pending_block();
    seq.push(item);
    seq
}

fn check_duplicates(path: &Path, body: &str, entry: &NewMatch) -> Result<()> {
    let matches = YAMLMatchGroup::parse_from_str(body)
        .with_context(|| format!("failed to parse {}", path.display()))?
        .matches
        .unwrap_or_default();

    if let Some(pat) = &entry.regex {
        ensure!(
            !matches
                .iter()
                .any(|m| m.regex.as_deref() == Some(pat.as_str())),
            "regex '{pat}' already exists in {}; pass --force to add a duplicate",
            path.display()
        );
    }

    for trigger in &entry.triggers {
        let exists = matches.iter().any(|m| {
            m.trigger.as_deref() == Some(trigger.as_str())
                || m.triggers
                    .as_ref()
                    .is_some_and(|ts| ts.iter().any(|t| t == trigger))
        });
        ensure!(
            !exists,
            "trigger '{trigger}' already exists in {}; pass --force to add a duplicate",
            path.display()
        );
    }

    Ok(())
}

fn validate_new_match(entry: &NewMatch) -> Result<()> {
    ensure!(
        !entry.triggers.is_empty() ^ entry.regex.is_some(),
        "provide either --trigger or --regex"
    );
    ensure!(
        entry.triggers.iter().all(|t| !t.trim().is_empty()),
        "trigger cannot be blank"
    );
    if let Some(pat) = &entry.regex {
        ensure!(!pat.is_empty(), "regex cannot be empty");
        Regex::new(pat).with_context(|| format!("invalid regex '{pat}'"))?;
    }
    Ok(())
}

fn yaml_scalar(value: &str) -> ScalarValue {
    let single_quotable = value.chars().all(|c| {
        matches!(c, '\t' | '\x20'..='\x7E' | '\u{A0}'..='\u{FFFD}' | '\u{10000}'..)
            && !matches!(c, '\u{2028}' | '\u{2029}' | '\u{FEFF}')
    });
    if single_quotable {
        ScalarValue::single_quoted(value)
    } else {
        ScalarValue::string(value)
    }
}

fn build_match_mapping(entry: &NewMatch) -> Mapping {
    let map = Mapping::new();
    if let Some(label) = &entry.label {
        map.set("label", yaml_scalar(label));
    }
    if let Some(pat) = &entry.regex {
        map.set("regex", yaml_scalar(pat));
    } else if entry.triggers.len() == 1 {
        map.set("trigger", yaml_scalar(&entry.triggers[0]));
    } else {
        let seq = Sequence::new_flow();
        for t in &entry.triggers {
            seq.push(yaml_scalar(t));
        }
        map.set("triggers", seq);
    }
    map.set("replace", yaml_scalar(&entry.replace));
    if entry.word {
        map.set("word", true);
    }
    if entry.propagate_case {
        map.set("propagate_case", true);
    }
    map
}

fn is_null_node(node: &yaml_edit::YamlNode) -> bool {
    node.as_scalar()
        .is_some_and(|s| matches!(s.as_string().as_str(), "" | "null" | "Null" | "NULL" | "~"))
}

fn validate_and_write(path: &Path, has_bom: bool, mut text: String) -> Result<()> {
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    let output = if has_bom {
        format!("\u{FEFF}{text}")
    } else {
        text
    };
    YAMLMatchGroup::parse_from_str(&output).context("generated invalid YAML")?;

    let target = match fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => fs::canonicalize(path)?,
        _ => path.to_path_buf(),
    };
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    let mut tmp = tempfile::Builder::new()
        .prefix(".espanso-")
        .suffix(".tmp")
        .tempfile_in(parent)?;
    tmp.write_all(output.as_bytes())?;
    tmp.as_file().sync_all()?;
    tmp.persist(&target).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matches::group::loader::yaml::parse::YAMLMatch;
    use tempdir::TempDir;

    fn mk(t: &str, r: &str) -> NewMatch {
        NewMatch {
            triggers: vec![t.into()],
            replace: r.into(),
            ..Default::default()
        }
    }

    fn load(p: &Path) -> Vec<YAMLMatch> {
        YAMLMatchGroup::parse_from_file(p)
            .unwrap()
            .matches
            .unwrap_or_default()
    }

    #[test]
    fn preserves_comments_and_handles_variants() {
        let dir = TempDir::new("edit_preserve").unwrap();
        let path = dir.path().join("base.yml");
        fs::write(
            &path,
            "# Top\nmatches:\n  # Keep\n  - trigger: \":hi\"\n    replace: \"hello\" # inline\n",
        )
        .unwrap();

        let has_comments = |p: &Path| {
            let s = fs::read_to_string(p).unwrap();
            s.contains("# Top") && s.contains("# Keep") && s.contains("# inline")
        };
        let mut bye = mk(":bye", "goodbye");
        bye.word = true;
        add_match(&path, &bye, false).unwrap();
        assert!(has_comments(&path) && load(&path).len() == 2);
        assert_eq!(remove_matches(&path, ":bye", false).unwrap(), 1);
        assert!(has_comments(&path) && load(&path)[0].trigger.as_deref() == Some(":hi"));

        for (name, initial) in [
            ("new.yml", None),
            ("comments.yml", Some("# Only comments\n")),
            ("flow.yml", Some("matches: []\n")),
            ("null.yml", Some("matches:\n")),
            ("imports.yml", Some("imports:\n  - \"_sub.yml\"\n")),
        ] {
            let p = dir.path().join(name);
            if let Some(c) = initial {
                fs::write(&p, c).unwrap();
            }
            add_match(&p, &mk(":x", "y"), false).unwrap();
            assert_eq!(load(&p)[0].trigger.as_deref(), Some(":x"), "{name}");
        }
    }

    #[test]
    fn remove_ambiguous_all_and_readd() {
        let dir = TempDir::new("edit_remove").unwrap();
        let path = dir.path().join("base.yml");
        let init = "matches:\n  - trigger: \":dup\"\n    replace: \"1\"\n  - triggers: [\":dup\", \":other\"]\n    replace: \"2\"\n";
        fs::write(&path, init).unwrap();

        assert!(remove_matches(&path, ":dup", false).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), init);
        assert_eq!(remove_matches(&path, ":dup", true).unwrap(), 2);

        let after = load(&path);
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].trigger.as_deref(), Some(":other"));
        assert!(after[0].triggers.is_none());
        assert_eq!(after[0].replace.as_deref(), Some("2"));

        assert_eq!(remove_matches(&path, ":other", false).unwrap(), 1);
        assert!(load(&path).is_empty());

        add_match(&path, &mk(":fresh", "ok"), false).unwrap();
        assert_eq!(load(&path)[0].trigger.as_deref(), Some(":fresh"));
    }

    #[test]
    fn remove_single_trigger_from_multi_trigger_entries() {
        let dir = TempDir::new("edit_remove_multi").unwrap();

        // 1. Flow sequence (3 -> 2 -> collapse to trigger -> delete whole entry), preserving comments & UTF-8
        let flow = dir.path().join("flow.yml");
        fs::write(
            &flow,
            "# Header\nmatches:\n  # Keep entry comment\n  - label: \"greet\"\n    triggers: [\":a\", \":b\", \":ñ 😀\"] # triggers note\n    replace: \"hello\" # inline\n",
        )
        .unwrap();

        assert_eq!(remove_matches(&flow, ":b", false).unwrap(), 1);
        let raw = fs::read_to_string(&flow).unwrap();
        assert!(
            raw.contains("# Header")
                && raw.contains("# Keep entry comment")
                && raw.contains("# triggers note")
                && raw.contains("# inline"),
            "{raw}"
        );
        let m = load(&flow);
        assert_eq!(m.len(), 1);
        assert_eq!(
            m[0].triggers.as_deref(),
            Some(&[":a".into(), ":ñ 😀".into()][..])
        );
        assert!(m[0].trigger.is_none());

        assert_eq!(remove_matches(&flow, ":a", false).unwrap(), 1);
        let raw = fs::read_to_string(&flow).unwrap();
        assert!(
            raw.contains("# Header")
                && raw.contains("# Keep entry comment")
                && raw.contains("# triggers note")
                && raw.contains("# inline")
                && raw.contains("trigger: ':ñ 😀'")
                && !raw.contains("triggers:"),
            "{raw}"
        );
        let m = load(&flow);
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].trigger.as_deref(), Some(":ñ 😀"));
        assert!(m[0].triggers.is_none());
        assert_eq!(m[0].label.as_deref(), Some("greet"));
        assert_eq!(m[0].replace.as_deref(), Some("hello"));

        assert_eq!(remove_matches(&flow, ":ñ 😀", false).unwrap(), 1);
        let raw = fs::read_to_string(&flow).unwrap();
        assert!(
            raw.contains("# Header") && raw.contains("# Keep entry comment"),
            "{raw}"
        );
        assert!(load(&flow).is_empty());

        // 2. Block sequence as first key (3 -> 2 keeping item comments -> collapse to trigger)
        let block = dir.path().join("block.yml");
        fs::write(
            &block,
            "matches:\n  - triggers: # block note\n      - \":x\" # keep x\n      - \":y\"\n      - \":z\" # keep z\n    replace: \"xyz\"\n",
        )
        .unwrap();

        assert_eq!(remove_matches(&block, ":y", false).unwrap(), 1);
        let raw = fs::read_to_string(&block).unwrap();
        assert!(
            raw.contains("# block note") && raw.contains("# keep x") && raw.contains("# keep z"),
            "{raw}"
        );
        assert_eq!(
            load(&block)[0].triggers.as_deref(),
            Some(&[":x".into(), ":z".into()][..])
        );

        assert_eq!(remove_matches(&block, ":x", false).unwrap(), 1);
        let raw = fs::read_to_string(&block).unwrap();
        assert!(
            raw.contains("# block note")
                && raw.contains("trigger: ':z'")
                && !raw.contains("triggers:"),
            "{raw}"
        );
        let m = load(&block);
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].trigger.as_deref(), Some(":z"));
        assert!(m[0].triggers.is_none());
        assert_eq!(m[0].replace.as_deref(), Some("xyz"));

        // 3. Single-element triggers list, duplicate occurrences, flow mapping, and trailing-EOF block sequence
        let edge = dir.path().join("edge.yml");
        fs::write(
            &edge,
            "matches:\n  - triggers: [\":only\"]\n    replace: \"one\"\n  - triggers: [\":dup2\", \":keep\", \":dup2\"]\n    replace: \"two\"\n  - triggers: [\":same\", \":same\"]\n    replace: \"three\"\n  - { triggers: [\":f1\", \":f2\"], replace: \"four\" }\n  - replace: \"five\"\n    triggers:\n      - \":last1\"\n      - \":last2\"",
        )
        .unwrap();

        assert_eq!(remove_matches(&edge, ":only", false).unwrap(), 1);
        assert_eq!(remove_matches(&edge, ":dup2", false).unwrap(), 1);
        assert_eq!(remove_matches(&edge, ":same", false).unwrap(), 1);
        assert_eq!(remove_matches(&edge, ":f1", false).unwrap(), 1);
        assert_eq!(remove_matches(&edge, ":last1", false).unwrap(), 1);

        let m = load(&edge);
        assert_eq!(m.len(), 3);
        assert_eq!(m[0].trigger.as_deref(), Some(":keep"));
        assert!(m[0].triggers.is_none());
        assert_eq!(m[0].replace.as_deref(), Some("two"));
        assert_eq!(m[1].trigger.as_deref(), Some(":f2"));
        assert!(m[1].triggers.is_none());
        assert_eq!(m[1].replace.as_deref(), Some("four"));
        assert_eq!(m[2].trigger.as_deref(), Some(":last2"));
        assert!(m[2].triggers.is_none());
        assert_eq!(m[2].replace.as_deref(), Some("five"));

        // 4. Unquoted #2748 flow triggers: 3 -> 2 in-place remove and 2 -> 1 collapse to quoted trigger
        let unquoted = dir.path().join("unquoted.yml");
        fs::write(
            &unquoted,
            "matches:\n  - triggers: [:-), :-D, :>]\n    replace: smile\n  - triggers: [:->,:>-]\n    replace: arrow\n",
        )
        .unwrap();
        assert_eq!(remove_matches(&unquoted, ":>", false).unwrap(), 1);
        assert_eq!(
            load(&unquoted)[0].triggers.as_deref(),
            Some(&[":-)".into(), ":-D".into()][..])
        );
        assert_eq!(remove_matches(&unquoted, ":-)", false).unwrap(), 1);
        assert_eq!(remove_matches(&unquoted, ":->", false).unwrap(), 1);
        let raw = fs::read_to_string(&unquoted).unwrap();
        assert!(
            raw.contains("trigger: ':-D'") && raw.contains("trigger: ':>-'"),
            "{raw}"
        );
        let m = load(&unquoted);
        assert_eq!(m.len(), 2);
        assert_eq!(m[0].trigger.as_deref(), Some(":-D"));
        assert!(m[0].triggers.is_none());
        assert_eq!(m[1].trigger.as_deref(), Some(":>-"));
        assert!(m[1].triggers.is_none());

        // 5. Multi-line remaining trigger in block and flow mappings, coexisting trigger+triggers, and literal '&' in quotes/comments
        let special = dir.path().join("special.yml");
        fs::write(
            &special,
            "matches:\n  - triggers: [\":m1\", \"line1\\nline2\"]\n    replace: \"multi\"\n  - { triggers: [\":fm1\", \"a\\nb\"], replace: \"flow-multi\" }\n  - trigger: \":primary\"\n    triggers: [\":aux1\", \":aux2\"]\n    replace: \"both\"\n  - triggers: [\"&not_anchor\", \":ok\"] # comment &t\n    replace: \"amp\"\n",
        )
        .unwrap();
        assert_eq!(remove_matches(&special, ":m1", false).unwrap(), 1);
        assert_eq!(remove_matches(&special, ":fm1", false).unwrap(), 1);
        assert_eq!(remove_matches(&special, ":aux1", false).unwrap(), 1);
        assert_eq!(remove_matches(&special, ":ok", false).unwrap(), 1);
        let m = load(&special);
        assert_eq!(m.len(), 4);
        assert_eq!(m[0].trigger.as_deref(), Some("line1\nline2"));
        assert_eq!(m[0].replace.as_deref(), Some("multi"));
        assert_eq!(m[1].trigger.as_deref(), Some("a\nb"));
        assert_eq!(m[1].replace.as_deref(), Some("flow-multi"));
        assert_eq!(m[2].trigger.as_deref(), Some(":primary"));
        assert_eq!(m[2].triggers.as_deref(), Some(&[":aux2".into()][..]));
        assert_eq!(m[3].trigger.as_deref(), Some("&not_anchor"));
        assert!(m[3].triggers.is_none());

        // 6. Aliased and anchored triggers fail closed without modifying file
        for (name, src, needle) in [
            (
                "aliased.yml",
                "_shared: &t [\":a\", \":b\"]\nmatches:\n  - triggers: *t\n    replace: \"hi\"\n",
                ":a",
            ),
            (
                "anchored_strip.yml",
                "matches:\n  - triggers: &t [\":a\", \":b\", \":c\"]\n    replace: \"hi\"\nextra: *t\n",
                ":c",
            ),
            (
                "anchored_collapse.yml",
                "matches:\n  - triggers: &t [\":a\", \":b\"]\n    replace: \"hi\"\nextra: *t\n",
                ":b",
            ),
        ] {
            let p = dir.path().join(name);
            fs::write(&p, src).unwrap();
            assert!(remove_matches(&p, needle, false).is_err(), "{name}");
            assert_eq!(fs::read_to_string(&p).unwrap(), src, "{name}");
        }
    }

    #[test]
    fn duplicate_check_and_force_append() {
        let dir = TempDir::new("edit_dup").unwrap();
        let path = dir.path().join("base.yml");
        let other = dir.path().join("other.yml");
        let init = "# Keep\nmatches:\n  - trigger: \":hi\"\n    replace: \"hello\"\n  - triggers: [\":a\", \":b\"]\n    replace: \"ab\"\n  - regex: \":d(?P<n>\\\\d+)\"\n    replace: \"num\"\n";
        fs::write(&path, init).unwrap();

        // Collisions against trigger, triggers, multi-trigger entry, and regex all fail without modifying file
        assert!(add_match(&path, &mk(":hi", "hello 2"), false).is_err());
        assert!(add_match(&path, &mk(":b", "b2"), false).is_err());
        let multi = NewMatch {
            triggers: vec![":new".into(), ":a".into()],
            replace: "both".into(),
            ..Default::default()
        };
        assert!(add_match(&path, &multi, false).is_err());
        let dup_regex = NewMatch {
            regex: Some(r":d(?P<n>\d+)".into()),
            replace: "num 2".into(),
            ..Default::default()
        };
        assert!(add_match(&path, &dup_regex, false).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), init);

        // Same trigger in another file is allowed (same-file check only)
        add_match(&other, &mk(":hi", "other"), false).unwrap();
        assert_eq!(load(&other).len(), 1);

        // Trigger and regex with the same pattern do not collide
        let regex_same_text = NewMatch {
            regex: Some(":hi".into()),
            replace: "regex hi".into(),
            ..Default::default()
        };
        add_match(&path, &regex_same_text, false).unwrap();

        // --force appends duplicates while preserving comments
        add_match(&path, &mk(":hi", "hello 2"), true).unwrap();
        add_match(&path, &dup_regex, true).unwrap();
        let content = fs::read_to_string(&path).unwrap();
        assert!(content.contains("# Keep"));
        let matches = load(&path);
        assert_eq!(matches.len(), 6);
        assert_eq!(matches[0].replace.as_deref(), Some("hello"));
        assert_eq!(matches[4].trigger.as_deref(), Some(":hi"));
        assert_eq!(matches[4].replace.as_deref(), Some("hello 2"));
        assert_eq!(matches[5].regex.as_deref(), Some(r":d(?P<n>\d+)"));
        assert_eq!(matches[5].replace.as_deref(), Some("num 2"));
    }

    #[test]
    fn keeps_utf8_readable_and_handles_quoting_edge_cases() {
        let dir = TempDir::new("edit_utf8").unwrap();
        let path = dir.path().join("base.yml");

        // Accented text, emoji, CJK, apostrophes, double quotes, and backslashes stay literal
        let mut utf8 = mk(":ñ", "It's café 😀 日本語 \"ok\" \\path");
        utf8.label = Some("España 👏🏼".into());
        add_match(&path, &utf8, false).unwrap();

        // Flow triggers with YAML indicators, commas, apostrophes, and UTF-8 stay safely quoted & readable
        let flow = NewMatch {
            triggers: vec![":->".into(), ":>-".into(), "a'b".into(), "a, ñ".into()],
            replace: "true".into(),
            ..Default::default()
        };
        add_match(&path, &flow, false).unwrap();

        // Regex with UTF-8 and backslashes stays literal
        let regex = NewMatch {
            regex: Some(r":año(?P<n>\d+)".into()),
            replace: "años".into(),
            ..Default::default()
        };
        add_match(&path, &regex, false).unwrap();

        // Multi-line replace with UTF-8 + trailing field (word: true) stays readable and valid
        let mut multiline = mk(":multi", "line 1 ñ\n  indented 😀");
        multiline.word = true;
        add_match(&path, &multiline, false).unwrap();

        // Control chars / CR / whitespace-only lines / tabs / empty string round-trip cleanly
        add_match(&path, &mk(":ctrl", "a\r\nb\x07\u{2028}c"), false).unwrap();
        add_match(&path, &mk(":wsline", "line 1\n \nline 2"), false).unwrap();
        add_match(&path, &mk(":tab", " col1\tcol2 "), false).unwrap();
        add_match(&path, &mk(":empty", ""), false).unwrap();

        // Brand-new file starting with a leading-space multi-line replace + trailing field
        let multi_path = dir.path().join("multi.yml");
        let mut first_multi = mk(":first", "  indented ñ\nline 2 😀");
        first_multi.word = true;
        add_match(&multi_path, &first_multi, false).unwrap();
        let multi_raw = fs::read_to_string(&multi_path).unwrap();
        assert!(
            multi_raw.contains("indented ñ") && multi_raw.contains("line 2 😀"),
            "expected literal UTF-8 in:\n{multi_raw}"
        );
        let multi_matches = load(&multi_path);
        assert_eq!(
            multi_matches[0].replace.as_deref(),
            Some("  indented ñ\nline 2 😀")
        );
        assert_eq!(multi_matches[0].word, Some(true));

        let raw = fs::read_to_string(&path).unwrap();
        for literal in [
            ":ñ",
            "café 😀 日本語",
            "España 👏🏼",
            "a, ñ",
            ":año",
            "line 1 ñ",
            "indented 😀",
        ] {
            assert!(
                raw.contains(literal),
                "expected literal '{literal}' in:\n{raw}"
            );
        }
        assert!(
            !raw.contains("\\xF1") && !raw.contains("\\U0001F600"),
            "unexpected unicode escape in:\n{raw}"
        );

        let matches = load(&path);
        assert_eq!(matches.len(), 8);
        assert_eq!(matches[0].label.as_deref(), Some("España 👏🏼"));
        assert_eq!(matches[0].trigger.as_deref(), Some(":ñ"));
        assert_eq!(
            matches[0].replace.as_deref(),
            Some("It's café 😀 日本語 \"ok\" \\path")
        );
        assert_eq!(
            matches[1].triggers.as_deref(),
            Some(&[":->".into(), ":>-".into(), "a'b".into(), "a, ñ".into()][..])
        );
        assert_eq!(matches[1].replace.as_deref(), Some("true"));
        assert_eq!(matches[2].regex.as_deref(), Some(r":año(?P<n>\d+)"));
        assert_eq!(matches[2].replace.as_deref(), Some("años"));
        assert_eq!(
            matches[3].replace.as_deref(),
            Some("line 1 ñ\n  indented 😀")
        );
        assert_eq!(matches[3].word, Some(true));
        assert_eq!(matches[4].replace.as_deref(), Some("a\r\nb\x07\u{2028}c"));
        assert_eq!(matches[5].replace.as_deref(), Some("line 1\n \nline 2"));
        assert_eq!(matches[6].replace.as_deref(), Some(" col1\tcol2 "));
        assert_eq!(matches[7].replace.as_deref(), Some(""));
    }

    #[test]
    fn inspect_match_file_returns_rev_indices_and_raw_yaml() {
        let dir = TempDir::new("edit_inspect").unwrap();
        let path = dir.path().join("base.yml");
        let src = "\u{FEFF}# Header\r\nmatches:\r\n  # Before first\r\n  - trigger: \":hi\"\r\n    replace: \"hello\" # inline\r\n  # Before second\r\n  - triggers: [:-), :-D]\r\n    replace: |\r\n      line 1\r\n        indented\r\n  - { regex: \":n(?P<x>\\\\d+)\", replace: \"{{x}}\" }\r\n";
        fs::write(&path, src).unwrap();

        let inspected = inspect_match_file(&path).unwrap();
        assert_eq!(inspected.rev, file_rev(src.as_bytes()));
        assert!(inspected.rev.starts_with("sha256:"));
        assert_eq!(inspected.rev.len(), "sha256:".len() + 64);
        assert_eq!(inspected.matches.len(), 3);

        assert_eq!(inspected.matches[0].index, 0);
        assert_eq!(inspected.matches[0].entry.trigger.as_deref(), Some(":hi"));
        assert_eq!(
            inspected.matches[0].raw_yaml,
            "trigger: \":hi\"\nreplace: \"hello\" # inline"
        );
        assert!(!inspected.matches[0].raw_yaml.contains("# Before second"));

        assert_eq!(inspected.matches[1].index, 1);
        assert_eq!(
            inspected.matches[1].entry.triggers.as_deref(),
            Some(&[":-)".into(), ":-D".into()][..])
        );
        assert_eq!(
            inspected.matches[1].raw_yaml,
            "triggers: [:-), :-D]\nreplace: |\n  line 1\n    indented"
        );

        assert_eq!(inspected.matches[2].index, 2);
        assert_eq!(
            inspected.matches[2].raw_yaml,
            "{ regex: \":n(?P<x>\\\\d+)\", replace: \"{{x}}\" }"
        );

        // Empty / comment-only / no-matches files return rev + empty list
        for (name, content) in [
            ("empty.yml", ""),
            ("comments.yml", "# just comments\n"),
            ("imports.yml", "imports:\n  - \"_sub.yml\"\n"),
            ("empty_seq.yml", "matches: []\n"),
            ("null_seq.yml", "matches:\n"),
        ] {
            let p = dir.path().join(name);
            fs::write(&p, content).unwrap();
            let res = inspect_match_file(&p).unwrap();
            assert_eq!(res.rev, file_rev(content.as_bytes()), "{name}");
            assert!(res.matches.is_empty(), "{name}");
        }

        // Aliased matches sequence fails closed (not index-editable)
        let aliased = dir.path().join("aliased.yml");
        fs::write(
            &aliased,
            "_m: &m\n  - trigger: \":a\"\n    replace: \"b\"\nmatches: *m\n",
        )
        .unwrap();
        assert!(inspect_match_file(&aliased).is_err());

        // Stream-level comments, %YAML directives, |+ keep chomping, and flow matches list
        let directive = dir.path().join("directive.yml");
        let directive_src = "%YAML 1.2\n# stream comment\n---\nmatches:\n  - trigger: \":keep\"\n    replace: |+\n      hello\n\n\n";
        fs::write(&directive, directive_src).unwrap();
        let d = inspect_match_file(&directive).unwrap();
        assert_eq!(d.rev, file_rev(directive_src.as_bytes()));
        assert_eq!(d.matches.len(), 1);
        assert_eq!(d.matches[0].entry.replace.as_deref(), Some("hello\n\n\n"));
        assert_eq!(
            d.matches[0].raw_yaml,
            "trigger: \":keep\"\nreplace: |+\n  hello\n\n"
        );

        let flow = dir.path().join("flow.yml");
        fs::write(
            &flow,
            "matches: [{ trigger: \":a\",\n    replace: \"b\" }]\n",
        )
        .unwrap();
        let f = inspect_match_file(&flow).unwrap();
        assert_eq!(
            f.matches[0].raw_yaml,
            "{ trigger: \":a\",\n    replace: \"b\" }"
        );
    }

    #[test]
    fn remove_match_at_checks_rev_and_preserves_formatting() {
        let dir = TempDir::new("edit_remove_index").unwrap();
        let path = dir.path().join("base.yml");
        let src = "\u{FEFF}%YAML 1.2\r\n# Stream note\r\n---\r\nmatches:\r\n  # First\r\n  - trigger: \":dup\"\r\n    replace: \"one\" # inline\r\n  - form: \"Hi [[name]]\"\r\n  - trigger: \":dup\"\r\n    replace: |+\r\n      two\r\n\r\n";
        fs::write(&path, src).unwrap();

        let rev0 = inspect_match_file(&path).unwrap().rev;
        // Remove duplicate at index 0 and keep index 1 (form) + index 2 (:dup)
        remove_match_at(&path, 0, &rev0).unwrap();
        let rev1 = inspect_match_file(&path).unwrap().rev;
        assert_ne!(rev1, rev0);
        let raw1 = fs::read_to_string(&path).unwrap();
        assert!(
            raw1.starts_with('\u{FEFF}')
                && raw1.contains("%YAML 1.2")
                && raw1.contains("# Stream note")
                && raw1.contains("# First"),
            "{raw1}"
        );
        let m1 = load(&path);
        assert_eq!(m1.len(), 2);
        assert_eq!(m1[0].form.as_deref(), Some("Hi [[name]]"));
        assert_eq!(m1[1].trigger.as_deref(), Some(":dup"));

        let is_conflict = |e: &anyhow::Error| e.downcast_ref::<RevConflictError>().is_some();

        // Stale rev returns RevConflictError even when index is now out of range
        let stale = remove_match_at(&path, 2, &rev0).unwrap_err();
        assert!(is_conflict(&stale) && stale.to_string().contains("the file rev doesn't match"));
        assert_eq!(fs::read_to_string(&path).unwrap(), raw1);

        // Malformed, truncated, or uppercased revs and out-of-range index return regular errors
        let upper_rev = format!("sha256:{}", rev1["sha256:".len()..].to_uppercase());
        for bad_rev in [
            "",
            "not-a-rev",
            "sha256:",
            ":abc",
            "sha256:0000",
            "SHA256:0000000000000000000000000000000000000000000000000000000000000000",
            upper_rev.as_str(),
        ] {
            let err = remove_match_at(&path, 0, bad_rev).unwrap_err();
            assert!(
                !is_conflict(&err)
                    && err
                        .to_string()
                        .contains(&format!("invalid rev '{bad_rev}'"))
            );
        }
        let oob = remove_match_at(&path, 9, &rev1).unwrap_err();
        assert!(!is_conflict(&oob) && oob.to_string().contains("match index 9"));

        // Remove trigger-less form entry by index, then remove last entry with optional rev on --trigger
        remove_match_at(&path, 0, &rev1).unwrap();
        let rev2 = inspect_match_file(&path).unwrap().rev;
        assert_eq!(load(&path).len(), 1);
        assert!(is_conflict(
            &remove_matches_with_rev(&path, ":dup", false, Some(&rev1)).unwrap_err()
        ));
        assert_eq!(
            remove_matches_with_rev(&path, ":dup", false, Some(&rev2)).unwrap(),
            1
        );
        assert!(load(&path).is_empty());

        // Flow sequence removal down to empty
        let flow = dir.path().join("flow.yml");
        fs::write(
            &flow,
            "matches: [{ trigger: \":a\", replace: \"1\" }, { trigger: \":b\", replace: \"2\" }]\n",
        )
        .unwrap();
        remove_match_at(&flow, 0, &inspect_match_file(&flow).unwrap().rev).unwrap();
        assert_eq!(load(&flow)[0].trigger.as_deref(), Some(":b"));
        remove_match_at(&flow, 0, &inspect_match_file(&flow).unwrap().rev).unwrap();
        assert!(load(&flow).is_empty());

        // Aliased matches and anchored entries fail closed without modifying file
        for (name, content) in [
            ("aliased.yml", "_m: &m\n  - trigger: \":a\"\n    replace: \"1\"\nmatches: *m\n"),
            ("anchored_block.yml", "matches:\n  - &a\n    trigger: \":a\"\n    replace: \"1\"\n  - *a\n"),
            ("anchored_nested.yml", "matches:\n  - trigger: \":a\"\n    replace: &r \"1\"\n  - trigger: \":b\"\n    replace: *r\n"),
            ("anchored_block_scalar.yml", "matches:\n  - replace: |2\n        hi\n    trigger: &e \":a\"\n  - trigger: *e\n    replace: \"2\"\n"),
            ("anchored_flow.yml", "matches: [&a { trigger: \":a\", replace: \"1\" }, *a]\n"),
        ] {
            let p = dir.path().join(name);
            fs::write(&p, content).unwrap();
            assert!(remove_match_at(&p, 0, &file_rev(content.as_bytes())).is_err(), "{name}");
            assert_eq!(fs::read_to_string(&p).unwrap(), content, "{name}");
        }

        // Literal '&' in quoted strings, plain scalars, comments, and unanchored flow sibling work
        let literal_amp = dir.path().join("amp.yml");
        let amp_src = "matches:\n  - trigger: \"&a\"\n    replace: \"1 & 2\" # comment &x\n  - trigger: \":b\"\n    replace: a\n      &z\n";
        fs::write(&literal_amp, amp_src).unwrap();
        remove_match_at(&literal_amp, 0, &file_rev(amp_src.as_bytes())).unwrap();
        remove_match_at(
            &literal_amp,
            0,
            &inspect_match_file(&literal_amp).unwrap().rev,
        )
        .unwrap();
        assert!(load(&literal_amp).is_empty());

        let flow_sibling = dir.path().join("flow_sibling.yml");
        let fs_src = "matches: [&a { trigger: \":a\", replace: \"1\" }, { trigger: \":b\", replace: \"2\" }]\n";
        fs::write(&flow_sibling, fs_src).unwrap();
        remove_match_at(&flow_sibling, 1, &file_rev(fs_src.as_bytes())).unwrap();
        assert_eq!(load(&flow_sibling).len(), 1);
    }
}
