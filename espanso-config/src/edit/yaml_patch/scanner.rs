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

use super::super::ConfigEditError;
use super::lexer::{
    advance_scan_state, check_no_anchors_or_aliases, is_blank_or_comment, is_doc_marker,
    is_sequence_item_line, leading_spaces, parse_mapping_key, split_lines, strip_inline_comment,
    strip_inline_comment_at_value, LineSpan, ScanState,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchSpan {
    pub index: usize,
    pub line_start: usize,
    pub line_end: usize,
    pub raw_yaml: String,
}

#[derive(Debug, Clone)]
pub(crate) struct MatchesSection {
    pub spans: Vec<MatchSpan>,
    pub matches_key_line: Option<usize>,
    pub matches_key_trailing_null: Option<(usize, usize)>,
    pub item_indent: usize,
    pub doc_end_line: Option<usize>,
}

#[derive(Debug, Clone)]
pub(crate) struct ConfigKeySpan {
    pub line_start: usize,
    pub line_end: usize,
}

#[derive(Debug, Clone)]
pub(crate) struct ConfigKeyScan {
    pub target_spans: Vec<ConfigKeySpan>,
    pub root_indent: usize,
    pub doc_end_line: Option<usize>,
}

trait LineVisitor {
    fn on_block_scalar_line(&mut self, line_idx: usize, trimmed: &str, keep_chomping: bool);
    fn on_multiline_flow_or_quote_line(
        &mut self,
        line_idx: usize,
        trimmed: &str,
        in_quote: bool,
    ) -> Result<(), ConfigEditError>;
    fn on_doc_end(&mut self, lines: &[LineSpan<'_>]);
    fn on_line(
        &mut self,
        line_idx: usize,
        line: &LineSpan<'_>,
        trimmed: &str,
        line_indent: usize,
        root_indent: usize,
        lines: &[LineSpan<'_>],
    ) -> Result<(), ConfigEditError>;
    fn on_eof(&mut self, lines: &[LineSpan<'_>]);
}

struct ScanSummary {
    root_indent: usize,
    doc_end_line: Option<usize>,
}

struct YamlLineScanner;

impl YamlLineScanner {
    fn run<V: LineVisitor>(
        lines: &[LineSpan<'_>],
        visitor: &mut V,
    ) -> Result<ScanSummary, ConfigEditError> {
        let mut state = ScanState::default();
        let mut root_indent: Option<usize> = None;
        let mut seen_doc_start = false;
        let mut seen_doc_end = false;
        let mut doc_end_line: Option<usize> = None;

        for (line_idx, line) in lines.iter().enumerate() {
            let scan_text = line.scan_text;
            let trimmed = scan_text.trim_start();
            let line_indent = leading_spaces(scan_text);

            if let Some(mut bs) = state.block_scalar {
                if trimmed.is_empty() {
                    visitor.on_block_scalar_line(line_idx, trimmed, bs.keep_chomping);
                    continue;
                }
                let min_indent = bs.min_content_indent.unwrap_or(bs.header_indent + 1);
                if line_indent >= min_indent {
                    if bs.min_content_indent.is_none() {
                        bs.min_content_indent = Some(line_indent.max(bs.header_indent + 1));
                        state.block_scalar = Some(bs);
                    }
                    visitor.on_block_scalar_line(line_idx, trimmed, bs.keep_chomping);
                    continue;
                }
                state.block_scalar = None;
            }

            if state.in_quote.is_some() || state.flow_depth > 0 {
                visitor.on_multiline_flow_or_quote_line(
                    line_idx,
                    trimmed,
                    state.in_quote.is_some(),
                )?;
                advance_scan_state(&mut state, scan_text, line_indent);
                continue;
            }

            if is_blank_or_comment(trimmed) {
                continue;
            }

            if line_indent == 0 && is_doc_marker(trimmed) {
                if trimmed.starts_with("---") {
                    if seen_doc_start || seen_doc_end || root_indent.is_some() {
                        return Err(ConfigEditError::UnsupportedStructure(
                            "multi-document YAML files are not supported".to_string(),
                        ));
                    }
                    seen_doc_start = true;
                } else {
                    seen_doc_end = true;
                    doc_end_line = Some(line_idx);
                    visitor.on_doc_end(lines);
                }
                continue;
            }

            if seen_doc_end {
                return Err(ConfigEditError::UnsupportedStructure(
                    "multi-document YAML files are not supported".to_string(),
                ));
            }

            let r_indent = *root_indent.get_or_insert(line_indent);
            visitor.on_line(line_idx, line, trimmed, line_indent, r_indent, lines)?;
            advance_scan_state(&mut state, scan_text, line_indent);
        }

        visitor.on_eof(lines);
        Ok(ScanSummary {
            root_indent: root_indent.unwrap_or(0),
            doc_end_line,
        })
    }
}

struct MatchesVisitor<'a> {
    content: &'a str,
    matches_key_line: Option<usize>,
    matches_key_indent: usize,
    matches_key_trailing_null: Option<(usize, usize)>,
    in_matches: bool,
    item_indent: Option<usize>,
    current_item_start: Option<usize>,
    current_item_last_content: usize,
    spans: Vec<MatchSpan>,
}

impl<'a> MatchesVisitor<'a> {
    fn new(content: &'a str) -> Self {
        Self {
            content,
            matches_key_line: None,
            matches_key_indent: 0,
            matches_key_trailing_null: None,
            in_matches: false,
            item_indent: None,
            current_item_start: None,
            current_item_last_content: 0,
            spans: Vec::new(),
        }
    }

    fn flush_current_item(&mut self, lines: &[LineSpan<'_>]) {
        if let Some(start) = self.current_item_start.take() {
            let end = self.current_item_last_content + 1;
            let raw_yaml =
                self.content[lines[start].byte_start..lines[end - 1].byte_end].to_string();
            self.spans.push(MatchSpan {
                index: self.spans.len(),
                line_start: start,
                line_end: end,
                raw_yaml,
            });
        }
    }
}

impl LineVisitor for MatchesVisitor<'_> {
    fn on_block_scalar_line(&mut self, line_idx: usize, trimmed: &str, keep_chomping: bool) {
        if self.current_item_start.is_some() && (!trimmed.is_empty() || keep_chomping) {
            self.current_item_last_content = line_idx;
        }
    }

    fn on_multiline_flow_or_quote_line(
        &mut self,
        line_idx: usize,
        trimmed: &str,
        in_quote: bool,
    ) -> Result<(), ConfigEditError> {
        if self.current_item_start.is_some() {
            self.current_item_last_content = line_idx;
        }
        if !in_quote && self.in_matches {
            check_no_anchors_or_aliases(strip_inline_comment(trimmed))?;
        }
        Ok(())
    }

    fn on_doc_end(&mut self, lines: &[LineSpan<'_>]) {
        if self.in_matches {
            self.flush_current_item(lines);
            self.in_matches = false;
        }
    }

    fn on_line(
        &mut self,
        line_idx: usize,
        line: &LineSpan<'_>,
        trimmed: &str,
        line_indent: usize,
        root_indent: usize,
        lines: &[LineSpan<'_>],
    ) -> Result<(), ConfigEditError> {
        if self.in_matches {
            if line_indent <= self.matches_key_indent && !is_sequence_item_line(trimmed) {
                self.flush_current_item(lines);
                self.in_matches = false;
            } else {
                check_no_anchors_or_aliases(strip_inline_comment(trimmed))?;

                let is_top_match_dash = is_sequence_item_line(trimmed)
                    && match self.item_indent {
                        Some(expected) => line_indent == expected,
                        None => line_indent >= self.matches_key_indent,
                    };

                if is_top_match_dash {
                    if self.item_indent.is_none() {
                        self.item_indent = Some(line_indent);
                    }
                    self.flush_current_item(lines);
                    self.current_item_start = Some(line_idx);
                    self.current_item_last_content = line_idx;
                } else if self.current_item_start.is_some() {
                    self.current_item_last_content = line_idx;
                } else {
                    return Err(ConfigEditError::UnsupportedStructure(
                        "unexpected non-sequence content inside 'matches:'".to_string(),
                    ));
                }
                return Ok(());
            }
        }

        if line_indent == root_indent {
            if let Some(pk) = parse_mapping_key(trimmed) {
                if pk.key == "matches" {
                    if self.matches_key_line.is_some() {
                        return Err(ConfigEditError::UnsupportedStructure(
                            "duplicate top-level 'matches' key".to_string(),
                        ));
                    }
                    let no_comment_raw = strip_inline_comment_at_value(pk.rest);
                    let rest_no_comment = no_comment_raw.trim();
                    if rest_no_comment.starts_with('[') {
                        return Err(ConfigEditError::UnsupportedStructure(
                            "inline flow 'matches: [...]' is not supported for line-span editing"
                                .to_string(),
                        ));
                    }
                    if rest_no_comment.starts_with('&') || rest_no_comment.starts_with('*') {
                        return Err(ConfigEditError::UnsupportedStructure(
                            "YAML anchors/aliases on 'matches' are not supported".to_string(),
                        ));
                    }
                    if !rest_no_comment.is_empty()
                        && rest_no_comment != "null"
                        && rest_no_comment != "~"
                    {
                        return Err(ConfigEditError::UnsupportedStructure(format!(
                            "unsupported value for 'matches': {rest_no_comment}"
                        )));
                    }

                    if rest_no_comment == "null" || rest_no_comment == "~" {
                        let after_colon_abs = line.byte_start + line_indent + pk.colon_end_offset;
                        let null_len = if no_comment_raw.len() < pk.rest.len() {
                            no_comment_raw.trim_end_matches([' ', '\t']).len()
                        } else {
                            no_comment_raw.len()
                        };
                        self.matches_key_trailing_null =
                            Some((after_colon_abs, after_colon_abs + null_len));
                    }

                    self.matches_key_line = Some(line_idx);
                    self.matches_key_indent = line_indent;
                    self.in_matches = true;
                }
            }
        }

        Ok(())
    }

    fn on_eof(&mut self, lines: &[LineSpan<'_>]) {
        self.flush_current_item(lines);
    }
}

struct ConfigKeyVisitor<'a> {
    target_key: &'a str,
    target_spans: Vec<ConfigKeySpan>,
    active_key_is_target: bool,
    active_key_start: usize,
    active_key_last_content: usize,
    active_key_had_inline_value: bool,
}

impl<'a> ConfigKeyVisitor<'a> {
    fn new(target_key: &'a str) -> Self {
        Self {
            target_key,
            target_spans: Vec::new(),
            active_key_is_target: false,
            active_key_start: 0,
            active_key_last_content: 0,
            active_key_had_inline_value: false,
        }
    }

    fn flush_active_key(&mut self) {
        if self.active_key_is_target {
            self.target_spans.push(ConfigKeySpan {
                line_start: self.active_key_start,
                line_end: self.active_key_last_content + 1,
            });
            self.active_key_is_target = false;
        }
    }
}

impl LineVisitor for ConfigKeyVisitor<'_> {
    fn on_block_scalar_line(&mut self, line_idx: usize, trimmed: &str, keep_chomping: bool) {
        if self.active_key_is_target && (!trimmed.is_empty() || keep_chomping) {
            self.active_key_last_content = line_idx;
        }
    }

    fn on_multiline_flow_or_quote_line(
        &mut self,
        line_idx: usize,
        _trimmed: &str,
        _in_quote: bool,
    ) -> Result<(), ConfigEditError> {
        if self.active_key_is_target {
            self.active_key_last_content = line_idx;
        }
        Ok(())
    }

    fn on_doc_end(&mut self, _lines: &[LineSpan<'_>]) {
        self.flush_active_key();
    }

    fn on_line(
        &mut self,
        line_idx: usize,
        _line: &LineSpan<'_>,
        trimmed: &str,
        line_indent: usize,
        root_indent: usize,
        _lines: &[LineSpan<'_>],
    ) -> Result<(), ConfigEditError> {
        let parsed = if line_indent == root_indent && !is_sequence_item_line(trimmed) {
            parse_mapping_key(trimmed)
        } else {
            None
        };

        if let Some(pk) = parsed {
            self.flush_active_key();
            if pk.key == self.target_key {
                self.active_key_is_target = true;
                self.active_key_start = line_idx;
                self.active_key_last_content = line_idx;
                self.active_key_had_inline_value =
                    !strip_inline_comment_at_value(pk.rest).trim().is_empty();
            }
        } else if self.active_key_is_target {
            if line_indent > root_indent
                || (!self.active_key_had_inline_value
                    && line_indent == root_indent
                    && is_sequence_item_line(trimmed))
            {
                self.active_key_last_content = line_idx;
            } else {
                self.flush_active_key();
            }
        }

        Ok(())
    }

    fn on_eof(&mut self, _lines: &[LineSpan<'_>]) {
        self.flush_active_key();
    }
}

/// Scan `matches:` top-level sequence and return `MatchSpan` entries with 0-based
/// half-open `[line_start, line_end)` line indices.
pub fn scan_match_spans(content: &str) -> Result<Vec<MatchSpan>, ConfigEditError> {
    Ok(scan_matches_section(content)?.spans)
}

pub(crate) fn scan_matches_section(content: &str) -> Result<MatchesSection, ConfigEditError> {
    let (_bom_len, lines) = split_lines(content);
    let mut visitor = MatchesVisitor::new(content);
    let summary = YamlLineScanner::run(&lines, &mut visitor)?;

    Ok(MatchesSection {
        spans: visitor.spans,
        matches_key_line: visitor.matches_key_line,
        matches_key_trailing_null: visitor.matches_key_trailing_null,
        item_indent: visitor
            .item_indent
            .unwrap_or(visitor.matches_key_indent + 2),
        doc_end_line: summary.doc_end_line,
    })
}

pub(crate) fn scan_config_key(
    lines: &[LineSpan<'_>],
    key: &str,
) -> Result<ConfigKeyScan, ConfigEditError> {
    let mut visitor = ConfigKeyVisitor::new(key);
    let summary = YamlLineScanner::run(lines, &mut visitor)?;
    Ok(ConfigKeyScan {
        target_spans: visitor.target_spans,
        root_indent: summary.root_indent,
        doc_end_line: summary.doc_end_line,
    })
}

#[cfg(test)]
mod tests {
    use super::scan_match_spans;
    use crate::edit::ConfigEditError;

    #[test]
    fn scan_ignores_nested_vars_and_triggers_sequences() {
        let yaml = r#"# Header
matches:
  - triggers:
      - ":hi"
      - ":hello"
    replace: "{{greeting}}"
    vars:
      - name: greeting
        type: echo
        params:
          echo: "Hi there"
  - trigger: ":bye"
    replace: "Bye"
"#;
        let spans = scan_match_spans(yaml).unwrap();
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0].line_start, 2);
        assert_eq!(spans[0].line_end, 11);
        assert_eq!(spans[1].line_start, 11);
        assert_eq!(spans[1].line_end, 13);
    }

    #[test]
    fn scan_handles_block_scalars_with_dashes_and_matches_text() {
        let yaml = r#"matches:
  - trigger: ":script"
    replace: |
      # shell comment
      - not a match
      matches:
        - also not a match
  - trigger: ":next"
    replace: "ok"
"#;
        let spans = scan_match_spans(yaml).unwrap();
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0].line_start, 1);
        assert_eq!(spans[0].line_end, 7);
        assert_eq!(spans[1].line_start, 7);
        assert_eq!(spans[1].line_end, 9);
    }

    #[test]
    fn scan_handles_plain_scalars_with_quotes_and_braces_p0_1() {
        let yaml = "\
matches:
  - trigger: \":90s\"
    replace: Back in the '90s!
  - trigger: \":quote2\"
    replace: Say \"hello without closing
  - trigger: \":brace\"
    replace: function() {
  - trigger: \":bracket\"
    replace: arr[0
  - trigger: \":last\"
    replace: ok
";
        let spans = scan_match_spans(yaml).unwrap();
        assert_eq!(spans.len(), 5);
        assert_eq!(spans[4].line_start, 9);
        assert_eq!(spans[4].line_end, 11);
    }

    #[test]
    fn scan_handles_block_scalar_on_sequence_item_line_p0_2() {
        let yaml = "\
matches:
  - replace: |
      hello
      world
    trigger: \":hi\"
  - trigger: \":next\"
    replace: \"ok\"
";
        let spans = scan_match_spans(yaml).unwrap();
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0].line_start, 1);
        assert_eq!(spans[0].line_end, 5);
        assert_eq!(spans[1].line_start, 5);
        assert_eq!(spans[1].line_end, 7);
    }

    #[test]
    fn scan_handles_block_scalar_variants() {
        let yaml = r#"matches:
  - trigger: ":a"
    replace: >-
      folded
      - not a match
  - trigger: ":b"
    replace: |2+
        indented two
      - still inside block

  - trigger: ":c"
    replace: >+
      another folded
"#;
        let spans = scan_match_spans(yaml).unwrap();
        assert_eq!(spans.len(), 3);
        assert_eq!(spans[0].line_start, 1);
        assert_eq!(spans[0].line_end, 5);
        assert_eq!(spans[1].line_start, 5);
        assert_eq!(spans[1].line_end, 10);
        assert_eq!(spans[2].line_start, 10);
        assert_eq!(spans[2].line_end, 13);
    }

    #[test]
    fn unsupported_structures_return_error() {
        let inline_flow = "matches: [{trigger: a, replace: b}]\n";
        assert!(matches!(
            scan_match_spans(inline_flow),
            Err(ConfigEditError::UnsupportedStructure(_))
        ));

        let duplicate_matches =
            "matches:\n  - trigger: a\n    replace: b\nmatches:\n  - trigger: c\n    replace: d\n";
        assert!(matches!(
            scan_match_spans(duplicate_matches),
            Err(ConfigEditError::UnsupportedStructure(_))
        ));

        let anchor_match = "matches:\n  - &base\n    trigger: a\n    replace: b\n";
        assert!(matches!(
            scan_match_spans(anchor_match),
            Err(ConfigEditError::UnsupportedStructure(_))
        ));

        let alias_val = "matches:\n  - trigger: a\n    replace: *shared\n";
        assert!(matches!(
            scan_match_spans(alias_val),
            Err(ConfigEditError::UnsupportedStructure(_))
        ));
    }
}
