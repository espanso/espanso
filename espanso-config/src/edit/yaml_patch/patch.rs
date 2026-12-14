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

use serde_norway::Value;

use super::super::{ConfigEditError, YAMLMatch};
use super::format::{format_scalar, format_yaml_match, push_key_value};
use super::lexer::{apply_eol, detect_eol, leading_spaces, split_lines};
use super::scanner::{scan_config_key, scan_matches_section};

fn insert_block_at(content: &str, insert_byte: usize, block: &str, eol: &str) -> String {
    let mut out = String::with_capacity(content.len() + block.len() + 4);
    out.push_str(&content[..insert_byte]);
    if !out.is_empty() && !out.ends_with('\n') && !out.ends_with('\u{FEFF}') {
        out.push_str(eol);
    }
    out.push_str(block);
    out.push_str(&content[insert_byte..]);
    out
}

/// Append `entry` at the end of `matches:` (or create `matches:` if absent),
/// preserving all existing comments and bytes above/below.
pub fn patch_add_match(content: &str, entry: &YAMLMatch) -> Result<String, ConfigEditError> {
    let section = scan_matches_section(content)?;
    let eol = detect_eol(content);
    let formatted = apply_eol(&format_yaml_match(entry, section.item_indent), eol);

    if let Some(last) = section.spans.last() {
        let (_bom_len, lines) = split_lines(content);
        let insert_byte = lines[last.line_end - 1].byte_end;
        return Ok(insert_block_at(content, insert_byte, &formatted, eol));
    }

    if let Some(key_line) = section.matches_key_line {
        let (_bom_len, lines) = split_lines(content);
        let insert_byte = lines[key_line].byte_end;
        let mut out = String::with_capacity(content.len() + formatted.len() + 2);
        if let Some((null_start, null_end)) = section.matches_key_trailing_null {
            out.push_str(&content[..null_start]);
            out.push_str(&content[null_end..insert_byte]);
        } else {
            out.push_str(&content[..insert_byte]);
        }
        if !out.ends_with('\n') {
            out.push_str(eol);
        }
        out.push_str(&formatted);
        out.push_str(&content[insert_byte..]);
        return Ok(out);
    }

    // No `matches:` key in file yet. Insert before `...` document-end marker if present.
    let (_bom_len, lines) = split_lines(content);
    let insert_byte = section
        .doc_end_line
        .map_or(content.len(), |idx| lines[idx].byte_start);
    let block = format!("matches:{eol}{formatted}");
    Ok(insert_block_at(content, insert_byte, &block, eol))
}

/// Replace only `[line_start, line_end)` of the match at `index`, preserving all
/// comments before/after and all other items byte-for-byte.
pub fn patch_update_match(
    content: &str,
    index: usize,
    entry: &YAMLMatch,
) -> Result<String, ConfigEditError> {
    let section = scan_matches_section(content)?;
    let count = section.spans.len();
    let span = section
        .spans
        .get(index)
        .ok_or(ConfigEditError::MatchIndexOutOfBounds { index, count })?;

    let (_bom_len, lines) = split_lines(content);
    let start_byte = lines[span.line_start].byte_start;
    let end_byte = lines[span.line_end - 1].byte_end;
    let item_indent = leading_spaces(lines[span.line_start].scan_text);

    let eol = detect_eol(content);
    let replacement = apply_eol(&format_yaml_match(entry, item_indent), eol);

    let mut out = String::with_capacity(content.len() + replacement.len());
    out.push_str(&content[..start_byte]);
    out.push_str(&replacement);
    out.push_str(&content[end_byte..]);
    Ok(out)
}

/// Remove only the target match span cleanly, preserving comments belonging to
/// neighboring items.
pub fn patch_remove_match(content: &str, index: usize) -> Result<String, ConfigEditError> {
    patch_remove_matches(content, &[index])
}

/// Remove multiple match entries at `indices` in descending order in a single
/// in-memory pass, preserving comments belonging to neighboring items.
pub fn patch_remove_matches(content: &str, indices: &[usize]) -> Result<String, ConfigEditError> {
    let section = scan_matches_section(content)?;
    let count = section.spans.len();

    let mut sorted = indices.to_vec();
    sorted.sort_unstable_by(|a, b| b.cmp(a));
    sorted.dedup();

    for &index in &sorted {
        if index >= count {
            return Err(ConfigEditError::MatchIndexOutOfBounds { index, count });
        }
    }

    if sorted.is_empty() {
        return Ok(content.to_string());
    }

    let (_bom_len, lines) = split_lines(content);
    let mut current = content.to_string();

    for index in sorted {
        let span = &section.spans[index];
        let start_byte = lines[span.line_start].byte_start;
        let mut end_byte = lines[span.line_end - 1].byte_end;

        // If the removed item is followed immediately by a blank line that only separated it
        // from the next item (with no comment right above the removed item), drop that single
        // separator blank line so we don't leave a blank gap right after `matches:`.
        if end_byte < current.len()
            && span.line_start > 0
            && !lines[span.line_start - 1].scan_text.trim().starts_with('#')
        {
            let rest = &current[end_byte..];
            let next_line_end_rel = rest.find('\n').map_or(rest.len(), |pos| pos + 1);
            let next_line_no_lf = rest[..next_line_end_rel].trim_end_matches(['\r', '\n']);
            if next_line_no_lf.trim().is_empty() {
                end_byte += next_line_end_rel;
            }
        }

        current.replace_range(start_byte..end_byte, "");
    }

    Ok(current)
}

/// Update an existing top-level key in a config YAML file, append it if missing and
/// `value.is_some()`, or delete it if `value.is_none()`, preserving all comments and
/// unrelated keys.
pub fn patch_config_key(
    content: &str,
    key: &str,
    value: Option<&Value>,
) -> Result<String, ConfigEditError> {
    if key.is_empty() || key.contains('\n') || key.contains('\r') {
        return Err(ConfigEditError::UnsupportedStructure(format!(
            "invalid config key name: {key:?}"
        )));
    }

    let (_bom_len, lines) = split_lines(content);
    let eol = detect_eol(content);
    let scan = scan_config_key(&lines, key)?;

    if scan.target_spans.len() > 1 {
        return Err(ConfigEditError::UnsupportedStructure(format!(
            "duplicate top-level key '{key}'"
        )));
    }

    let indent = scan.root_indent;

    match (scan.target_spans.first(), value) {
        (Some(span), Some(val)) => {
            let start_byte = lines[span.line_start].byte_start;
            let end_byte = lines[span.line_end - 1].byte_end;
            let mut formatted_lines = Vec::new();
            push_key_value(&mut formatted_lines, &format_scalar(key), val, indent);
            let mut replacement = formatted_lines.join("\n");
            replacement.push('\n');
            let replacement = apply_eol(&replacement, eol);

            let mut out = String::with_capacity(content.len() + replacement.len());
            out.push_str(&content[..start_byte]);
            out.push_str(&replacement);
            out.push_str(&content[end_byte..]);
            Ok(out)
        }
        (Some(span), None) => {
            let start_byte = lines[span.line_start].byte_start;
            let mut end_byte = lines[span.line_end - 1].byte_end;
            if span.line_end < lines.len()
                && lines[span.line_end].scan_text.trim().is_empty()
                && (span.line_start == 0
                    || !lines[span.line_start - 1].scan_text.trim().starts_with('#'))
            {
                end_byte = lines[span.line_end].byte_end;
            }

            let mut out = String::with_capacity(content.len());
            out.push_str(&content[..start_byte]);
            out.push_str(&content[end_byte..]);
            Ok(out)
        }
        (None, Some(val)) => {
            let mut formatted_lines = Vec::new();
            push_key_value(&mut formatted_lines, &format_scalar(key), val, indent);
            let mut addition = formatted_lines.join("\n");
            addition.push('\n');
            let addition = apply_eol(&addition, eol);

            let insert_byte = scan
                .doc_end_line
                .map_or(content.len(), |idx| lines[idx].byte_start);
            Ok(insert_block_at(content, insert_byte, &addition, eol))
        }
        (None, None) => Ok(content.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        patch_add_match, patch_config_key, patch_remove_match, patch_remove_matches,
        patch_update_match,
    };
    use crate::edit::{ConfigEditError, YAMLMatch, YAMLMatchGroup};
    use serde_norway::Value;

    fn basic_match(trigger: &str, replace: &str) -> YAMLMatch {
        YAMLMatch {
            trigger: Some(trigger.to_string()),
            replace: Some(replace.to_string()),
            ..Default::default()
        }
    }

    #[test]
    fn add_update_remove_preserve_comments_and_blank_lines() {
        let original = "\
# Top file comment
# Keep me intact

imports:
  - \"_common.yml\"

matches:
  # Greeting match
  - trigger: \":hi\"
    replace: \"hello\"

  # Farewell match
  - trigger: \":bye\"
    replace: \"goodbye\"

# Footer comment
";

        let added = patch_add_match(original, &basic_match(":yo", "sup")).unwrap();
        assert!(added.starts_with("# Top file comment\n# Keep me intact\n\nimports:\n"));
        assert!(added.contains("  # Greeting match\n"));
        assert!(added.contains("  # Farewell match\n"));
        assert!(added.ends_with("\n# Footer comment\n"));
        let parsed = YAMLMatchGroup::parse_from_str(&added).unwrap();
        assert_eq!(parsed.matches.as_ref().unwrap().len(), 3);

        let updated = patch_update_match(&added, 0, &basic_match(":hey", "hi there")).unwrap();
        assert!(updated.contains(
            "  # Greeting match\n  - trigger: \":hey\"\n    replace: hi there\n\n  # Farewell match\n"
        ));
        assert!(updated.contains("- trigger: \":yo\"\n    replace: sup\n\n# Footer comment\n"));

        let removed = patch_remove_match(&updated, 1).unwrap();
        assert!(removed.contains("  # Greeting match\n"));
        assert!(removed.contains("  # Farewell match\n"));
        assert!(!removed.contains(":bye"));
        let parsed_after_remove = YAMLMatchGroup::parse_from_str(&removed).unwrap();
        assert_eq!(parsed_after_remove.matches.as_ref().unwrap().len(), 2);
    }

    #[test]
    fn add_match_creates_matches_section_when_absent_and_handles_doc_end_p0_5() {
        let original = "# Just a comment\n";
        let added = patch_add_match(original, &basic_match(":test", "ok")).unwrap();
        assert_eq!(
            added,
            "# Just a comment\nmatches:\n  - trigger: \":test\"\n    replace: ok\n"
        );
        let parsed = YAMLMatchGroup::parse_from_str(&added).unwrap();
        assert_eq!(parsed.matches.unwrap().len(), 1);

        let with_doc_end = "---\nimports:\n  - \"_common.yml\"\n...\n# end comment\n";
        let added_doc_end = patch_add_match(with_doc_end, &basic_match(":test", "ok")).unwrap();
        assert_eq!(
            added_doc_end,
            "---\nimports:\n  - \"_common.yml\"\nmatches:\n  - trigger: \":test\"\n    replace: ok\n...\n# end comment\n"
        );
        let parsed_doc_end = YAMLMatchGroup::parse_from_str(&added_doc_end).unwrap();
        assert_eq!(parsed_doc_end.matches.unwrap().len(), 1);
    }

    #[test]
    fn add_match_preserves_inline_comment_on_null_matches_p0_4() {
        for (input, expected) in [
            (
                "matches: null # keep comment\n",
                "matches: # keep comment\n  - trigger: \":hi\"\n    replace: ok\n",
            ),
            (
                "matches: ~   # keep comment\n",
                "matches:   # keep comment\n  - trigger: \":hi\"\n    replace: ok\n",
            ),
            (
                "\"matches\": null # quoted key\n",
                "\"matches\": # quoted key\n  - trigger: \":hi\"\n    replace: ok\n",
            ),
            (
                "matches: null\n",
                "matches:\n  - trigger: \":hi\"\n    replace: ok\n",
            ),
        ] {
            let added = patch_add_match(input, &basic_match(":hi", "ok")).unwrap();
            assert_eq!(added, expected, "mismatch for {input:?}");
            let parsed = YAMLMatchGroup::parse_from_str(&added).unwrap();
            assert_eq!(parsed.matches.unwrap().len(), 1);
        }
    }

    #[test]
    fn bom_and_crlf_are_preserved() {
        let original =
            "\u{FEFF}# Header\r\nmatches:\r\n  - trigger: \":a\"\r\n    replace: \"1\"\r\n";
        let added = patch_add_match(original, &basic_match(":b", "2")).unwrap();
        assert!(added.starts_with('\u{FEFF}'));
        assert!(added.contains("\r\n"));
        let stripped = added.replace("\r\n", "");
        assert!(
            !stripped.contains('\n'),
            "unexpected bare LF in CRLF file: {added:?}"
        );
        let parsed = YAMLMatchGroup::parse_from_str(&added).unwrap();
        assert_eq!(parsed.matches.unwrap().len(), 2);
    }

    #[test]
    fn patch_remove_matches_removes_multiple_atomically() {
        let yaml = "\
matches:
  - trigger: \":a\"
    replace: \"1\"

  - trigger: \":b\"
    replace: \"2\"

  - trigger: \":c\"
    replace: \"3\"
  - trigger: \":d\"
    replace: \"4\"
";
        let updated = patch_remove_matches(yaml, &[0, 2, 2, 3]).unwrap();
        let parsed = YAMLMatchGroup::parse_from_str(&updated)
            .unwrap()
            .matches
            .unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].trigger.as_deref(), Some(":b"));

        let err = patch_remove_matches(yaml, &[1, 99]).unwrap_err();
        assert!(matches!(
            err,
            ConfigEditError::MatchIndexOutOfBounds {
                index: 99,
                count: 4
            }
        ));
    }

    #[test]
    fn keep_chomping_block_scalar_add_update_remove() {
        for header in ["|+", ">+"] {
            let yaml = format!(
                "matches:\n  - trigger: \":keep\"\n    replace: {header}\n      line one\n\n\n"
            );
            let parsed_before = YAMLMatchGroup::parse_from_str(&yaml)
                .unwrap()
                .matches
                .unwrap()
                .remove(0)
                .replace;

            let added = patch_add_match(&yaml, &basic_match(":next", "ok")).unwrap();
            let parsed_matches = YAMLMatchGroup::parse_from_str(&added)
                .unwrap()
                .matches
                .unwrap();
            assert_eq!(parsed_matches.len(), 2);
            assert_eq!(parsed_before, parsed_matches[0].replace);
        }

        let yaml = "\
matches:
  - trigger: \":keep\"
    replace: |+
      first line


  - trigger: \":second\"
    replace: \"two\"
";
        let updated = patch_update_match(yaml, 0, &basic_match(":keep", "replaced")).unwrap();
        let parsed_updated = YAMLMatchGroup::parse_from_str(&updated)
            .unwrap()
            .matches
            .unwrap();
        assert_eq!(parsed_updated.len(), 2);
        assert_eq!(parsed_updated[0].replace.as_deref(), Some("replaced"));

        let removed = patch_remove_match(yaml, 0).unwrap();
        let parsed_removed = YAMLMatchGroup::parse_from_str(&removed)
            .unwrap()
            .matches
            .unwrap();
        assert_eq!(parsed_removed.len(), 1);
        assert_eq!(parsed_removed[0].trigger.as_deref(), Some(":second"));
    }

    #[test]
    fn config_key_patch_preserves_comments_doc_end_and_crlf() {
        let original = "\
# Main config
enable: true

# Extra includes comment
extra_includes:
  - \"../match/custom.yml\"
  - \"../match/extra.yml\"

# Trailing comment
search_trigger: off
...
";
        let new_includes =
            Value::Sequence(vec![Value::String("../match/only_one.yml".to_string())]);
        let updated = patch_config_key(original, "extra_includes", Some(&new_includes)).unwrap();
        assert!(updated.contains("# Main config\nenable: true\n"));
        assert!(updated
            .contains("# Extra includes comment\nextra_includes:\n  - ../match/only_one.yml\n"));
        assert!(!updated.contains("custom.yml"));

        let appended = patch_config_key(
            &updated,
            "paste_shortcut",
            Some(&Value::String("CTRL+SHIFT+V".to_string())),
        )
        .unwrap();
        assert!(appended.ends_with("paste_shortcut: CTRL+SHIFT+V\n...\n"));

        let deleted = patch_config_key(&appended, "extra_includes", None).unwrap();
        assert!(!deleted.contains("extra_includes"));
        assert!(deleted.contains("# Trailing comment\nsearch_trigger: off\n"));

        let crlf = "\u{FEFF}# Header\r\nenable: true\r\nkeyboard_layout:\r\n  layout: us\r\n";
        let crlf_updated = patch_config_key(crlf, "enable", Some(&Value::Bool(false))).unwrap();
        assert!(crlf_updated.starts_with(
            "\u{FEFF}# Header\r\nenable: false\r\nkeyboard_layout:\r\n  layout: us\r\n"
        ));
        assert!(!crlf_updated.replace("\r\n", "").contains('\n'));
    }
}
