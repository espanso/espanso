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

#[derive(Debug, Clone)]
pub(crate) struct LineSpan<'a> {
    pub scan_text: &'a str,
    pub byte_start: usize,
    pub byte_end: usize,
}

pub(crate) struct ParsedKey<'a> {
    pub key: String,
    pub rest: &'a str,
    pub colon_end_offset: usize,
}

#[derive(Debug, Default)]
pub(crate) struct ScanState {
    pub in_quote: Option<char>,
    pub flow_depth: usize,
    pub flow_expecting_value: bool,
    pub pending_block_value: bool,
    pub block_scalar: Option<BlockScalarState>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct BlockScalarState {
    pub header_indent: usize,
    pub min_content_indent: Option<usize>,
    pub keep_chomping: bool,
}

#[derive(Debug, Clone, Copy)]
struct BlockHeader {
    explicit_indent: Option<usize>,
    keep_chomping: bool,
}

/// Split `content` into line spans with 0-based indices and exact byte ranges.
/// Preserves UTF-8 BOM at byte 0 outside `lines[0].byte_start` so patching line 0
/// never strips the BOM.
pub(crate) fn split_lines(content: &str) -> (usize, Vec<LineSpan<'_>>) {
    let bom_len = if content.starts_with('\u{FEFF}') {
        '\u{FEFF}'.len_utf8()
    } else {
        0
    };

    if bom_len == content.len() {
        return (bom_len, Vec::new());
    }

    let mut lines = Vec::new();
    let bytes = content.as_bytes();
    let mut start = bom_len;

    while start < bytes.len() {
        let mut idx = start;
        while idx < bytes.len() && bytes[idx] != b'\n' {
            idx += 1;
        }
        let no_lf_end = if idx > start && bytes[idx - 1] == b'\r' {
            idx - 1
        } else {
            idx
        };
        let byte_end = if idx < bytes.len() { idx + 1 } else { idx };
        lines.push(LineSpan {
            scan_text: &content[start..no_lf_end],
            byte_start: start,
            byte_end,
        });
        start = byte_end;
    }

    (bom_len, lines)
}

pub(crate) fn detect_eol(content: &str) -> &'static str {
    if content.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

pub(crate) fn apply_eol(text: &str, eol: &str) -> String {
    if eol == "\n" {
        text.to_string()
    } else {
        text.replace('\n', eol)
    }
}

pub(crate) fn leading_spaces(s: &str) -> usize {
    s.bytes().take_while(|&b| b == b' ').count()
}

pub(crate) fn is_blank_or_comment(s: &str) -> bool {
    let trimmed = s.trim();
    trimmed.is_empty() || trimmed.starts_with('#')
}

pub(crate) fn is_doc_marker(trimmed: &str) -> bool {
    for marker in ["---", "..."] {
        if let Some(rest) = trimmed.strip_prefix(marker) {
            if rest.is_empty()
                || rest.starts_with(' ')
                || rest.starts_with('\t')
                || rest.starts_with('#')
            {
                return true;
            }
        }
    }
    false
}

pub(crate) fn is_sequence_item_line(trimmed: &str) -> bool {
    trimmed == "-" || trimmed.starts_with("- ") || trimmed.starts_with("-\t")
}

fn find_plain_comment(text: &str, start_byte: usize) -> Option<usize> {
    let mut prev_ch = text[..start_byte].chars().next_back();
    for (rel_idx, c) in text[start_byte..].char_indices() {
        if c == '#' && prev_ch.is_none_or(|p| matches!(p, ' ' | '\t')) {
            return Some(start_byte + rel_idx);
        }
        prev_ch = Some(c);
    }
    None
}

fn scan_flow_or_quote(state: &mut ScanState, text: &str, start_byte: usize) -> Option<usize> {
    let mut prev_ch = text[..start_byte].chars().next_back();
    let mut chars = text[start_byte..].char_indices().peekable();
    let mut just_closed_quote = false;

    while let Some((rel_idx, c)) = chars.next() {
        let abs_idx = start_byte + rel_idx;
        match state.in_quote {
            Some('\'') => {
                if c == '\'' {
                    if chars.peek().is_some_and(|&(_, next_c)| next_c == '\'') {
                        chars.next();
                        prev_ch = Some('\'');
                        continue;
                    }
                    state.in_quote = None;
                    just_closed_quote = true;
                }
            }
            Some('"') => {
                if c == '\\' {
                    if let Some((_, esc)) = chars.next() {
                        prev_ch = Some(esc);
                    }
                    continue;
                }
                if c == '"' {
                    state.in_quote = None;
                    just_closed_quote = true;
                }
            }
            Some(_) => {}
            None => {
                if c == '#' && prev_ch.is_none_or(|p| matches!(p, ' ' | '\t')) {
                    return Some(abs_idx);
                }
                if state.flow_depth == 0 {
                    prev_ch = Some(c);
                    continue;
                }
                if matches!(c, ' ' | '\t') {
                    prev_ch = Some(c);
                    continue;
                }
                if (c == '\'' || c == '"') && state.flow_expecting_value {
                    state.in_quote = Some(c);
                    state.flow_expecting_value = false;
                    just_closed_quote = false;
                } else if c == '[' || c == '{' {
                    state.flow_depth += 1;
                    state.flow_expecting_value = true;
                    just_closed_quote = false;
                } else if c == ']' || c == '}' {
                    state.flow_depth = state.flow_depth.saturating_sub(1);
                    state.flow_expecting_value = false;
                    just_closed_quote = false;
                } else if c == ','
                    || c == '?'
                    || (c == ':'
                        && (just_closed_quote
                            || chars.peek().is_none_or(|&(_, next_c)| {
                                matches!(next_c, ' ' | '\t' | ',' | ']' | '}')
                            })))
                {
                    state.flow_expecting_value = true;
                    just_closed_quote = false;
                } else {
                    state.flow_expecting_value = false;
                    just_closed_quote = false;
                }
            }
        }
        prev_ch = Some(c);
    }

    None
}

fn scan_value_from(
    state: &mut ScanState,
    text: &str,
    mut cursor: usize,
    header_indent: usize,
    at_value_start: bool,
) -> Option<usize> {
    while cursor < text.len() && matches!(text.as_bytes()[cursor], b' ' | b'\t') {
        cursor += 1;
    }

    if cursor >= text.len() {
        if at_value_start {
            state.pending_block_value = true;
        }
        return None;
    }

    if text.as_bytes()[cursor] == b'#'
        && (cursor == 0 || matches!(text.as_bytes()[cursor - 1], b' ' | b'\t'))
    {
        if at_value_start {
            state.pending_block_value = true;
        }
        return Some(cursor);
    }

    if !at_value_start {
        return find_plain_comment(text, cursor);
    }

    // Skip optional YAML node properties (`!tag`, `&anchor`) before inspecting the value token.
    let mut val_cursor = cursor;
    while val_cursor < text.len() && matches!(text.as_bytes()[val_cursor], b'!' | b'&') {
        while val_cursor < text.len() && !matches!(text.as_bytes()[val_cursor], b' ' | b'\t') {
            val_cursor += 1;
        }
        while val_cursor < text.len() && matches!(text.as_bytes()[val_cursor], b' ' | b'\t') {
            val_cursor += 1;
        }
    }

    if val_cursor >= text.len() {
        state.pending_block_value = true;
        return None;
    }
    if text.as_bytes()[val_cursor] == b'#'
        && (val_cursor == 0 || matches!(text.as_bytes()[val_cursor - 1], b' ' | b'\t'))
    {
        state.pending_block_value = true;
        return Some(val_cursor);
    }

    let first_byte = text.as_bytes()[val_cursor];
    if first_byte == b'|' || first_byte == b'>' {
        let comment_pos = find_plain_comment(text, val_cursor);
        let val_no_comment = match comment_pos {
            Some(pos) => &text[val_cursor..pos],
            None => &text[val_cursor..],
        };
        if let Some(header) = parse_block_scalar_header(val_no_comment) {
            state.block_scalar = Some(BlockScalarState {
                header_indent,
                min_content_indent: header.explicit_indent.map(|d| header_indent + d),
                keep_chomping: header.keep_chomping,
            });
        }
        return comment_pos;
    }

    if first_byte == b'\'' || first_byte == b'"' {
        state.in_quote = Some(first_byte as char);
        return scan_flow_or_quote(state, text, val_cursor + 1);
    }

    if first_byte == b'[' || first_byte == b'{' {
        state.flow_depth = 1;
        state.flow_expecting_value = true;
        return scan_flow_or_quote(state, text, val_cursor + 1);
    }

    find_plain_comment(text, val_cursor)
}

fn scan_block_line(state: &mut ScanState, scan_text: &str, line_indent: usize) -> Option<usize> {
    let trimmed = &scan_text[line_indent..];
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('#') {
        return Some(line_indent);
    }

    let mut cursor = line_indent;
    let mut saw_dash = false;
    let mut last_dash_indent = line_indent;

    loop {
        let rest = &scan_text[cursor..];
        if rest == "-" {
            saw_dash = true;
            last_dash_indent = cursor;
            cursor = scan_text.len();
            break;
        } else if rest.starts_with("- ") || rest.starts_with("-\t") {
            saw_dash = true;
            last_dash_indent = cursor;
            cursor += 1;
            while cursor < scan_text.len() && matches!(scan_text.as_bytes()[cursor], b' ' | b'\t') {
                cursor += 1;
            }
        } else {
            break;
        }
    }

    let (header_indent, at_value_start) = if cursor < scan_text.len() {
        let rest = &scan_text[cursor..];
        if let Some(pk) = parse_mapping_key(rest) {
            let key_col = cursor;
            cursor += pk.colon_end_offset;
            (key_col, true)
        } else if saw_dash {
            (last_dash_indent, true)
        } else {
            (line_indent, state.pending_block_value)
        }
    } else {
        (last_dash_indent, true)
    };

    state.pending_block_value = false;
    scan_value_from(state, scan_text, cursor, header_indent, at_value_start)
}

pub(crate) fn advance_scan_state(state: &mut ScanState, scan_text: &str, line_indent: usize) {
    if state.in_quote.is_some() || state.flow_depth > 0 {
        scan_flow_or_quote(state, scan_text, 0);
    } else {
        scan_block_line(state, scan_text, line_indent);
    }
}

pub(crate) fn strip_inline_comment(line: &str) -> &str {
    let mut state = ScanState::default();
    let indent = leading_spaces(line);
    match scan_block_line(&mut state, line, indent) {
        Some(pos) => &line[..pos],
        None => line,
    }
}

pub(crate) fn strip_inline_comment_at_value(value_slice: &str) -> &str {
    let mut state = ScanState::default();
    match scan_value_from(&mut state, value_slice, 0, 0, true) {
        Some(pos) => &value_slice[..pos],
        None => value_slice,
    }
}

fn finish_quoted_key(trimmed: &str, key: String, after_quote_idx: usize) -> Option<ParsedKey<'_>> {
    let after_quote = trimmed[after_quote_idx..].trim_start_matches([' ', '\t']);
    let rest = after_quote.strip_prefix(':')?;
    if rest.is_empty() || rest.starts_with(' ') || rest.starts_with('\t') || rest.starts_with('#') {
        return Some(ParsedKey {
            key,
            rest,
            colon_end_offset: trimmed.len() - rest.len(),
        });
    }
    None
}

/// Parse a block mapping key at the start of `trimmed`.
pub(crate) fn parse_mapping_key(trimmed: &str) -> Option<ParsedKey<'_>> {
    if trimmed.is_empty()
        || trimmed.starts_with('#')
        || trimmed.starts_with('[')
        || trimmed.starts_with('{')
        || is_sequence_item_line(trimmed)
        || is_doc_marker(trimmed)
    {
        return None;
    }

    let bytes = trimmed.as_bytes();
    if bytes[0] == b'"' || bytes[0] == b'\'' {
        let quote = bytes[0] as char;
        let mut i = 1;
        let mut key = String::new();
        while i < trimmed.len() {
            let ch = trimmed[i..].chars().next()?;
            let ch_len = ch.len_utf8();
            if quote == '\'' && ch == '\'' {
                if trimmed[i + ch_len..].starts_with('\'') {
                    key.push('\'');
                    i += ch_len + 1;
                    continue;
                }
                return finish_quoted_key(trimmed, key, i + ch_len);
            } else if quote == '"' && ch == '\\' {
                i += ch_len;
                let esc = trimmed[i..].chars().next()?;
                key.push(esc);
                i += esc.len_utf8();
                continue;
            } else if quote == '"' && ch == '"' {
                return finish_quoted_key(trimmed, key, i + ch_len);
            }
            key.push(ch);
            i += ch_len;
        }
        return None;
    }

    let chars: Vec<(usize, char)> = trimmed.char_indices().collect();
    for (idx, &(byte_pos, c)) in chars.iter().enumerate() {
        if c == '#' && (idx == 0 || matches!(chars[idx - 1].1, ' ' | '\t')) {
            return None;
        }
        if c == ':' {
            let after_colon = &trimmed[byte_pos + 1..];
            if after_colon.is_empty()
                || after_colon.starts_with(' ')
                || after_colon.starts_with('\t')
                || after_colon.starts_with('#')
            {
                let key = trimmed[..byte_pos].trim_end();
                if key.is_empty() {
                    return None;
                }
                return Some(ParsedKey {
                    key: key.to_string(),
                    rest: after_colon,
                    colon_end_offset: byte_pos + 1,
                });
            }
        }
    }

    None
}

fn parse_block_scalar_header(value_part_no_comment: &str) -> Option<BlockHeader> {
    let mut s = value_part_no_comment.trim();
    if s.is_empty() {
        return None;
    }

    while s.starts_with('!') || s.starts_with('&') {
        let pos = s.find([' ', '\t'])?;
        s = s[pos..].trim_start();
    }

    let first = s.chars().next()?;
    if first != '|' && first != '>' {
        return None;
    }

    let mut explicit_indent = None;
    let mut keep_chomping = false;
    for ch in s[1..].chars() {
        match ch {
            '+' => keep_chomping = true,
            '-' => {}
            '1'..='9' => explicit_indent = Some(ch.to_digit(10).unwrap_or(0) as usize),
            _ => return None,
        }
    }

    Some(BlockHeader {
        explicit_indent,
        keep_chomping,
    })
}

pub(crate) fn check_no_anchors_or_aliases(trimmed_no_comment: &str) -> Result<(), ConfigEditError> {
    let check_token = |tok: &str| -> Result<(), ConfigEditError> {
        let t = tok.trim_start();
        if t.starts_with('&') || t.starts_with('*') {
            return Err(ConfigEditError::UnsupportedStructure(
                "YAML anchors and aliases (&/*) are not supported in line-span editing".to_string(),
            ));
        }
        Ok(())
    };

    if is_sequence_item_line(trimmed_no_comment) {
        let after_dash = trimmed_no_comment
            .strip_prefix('-')
            .unwrap_or("")
            .trim_start();
        check_token(after_dash)?;
        if let Some(pk) = parse_mapping_key(after_dash) {
            check_token(pk.rest)?;
        }
    } else if let Some(pk) = parse_mapping_key(trimmed_no_comment) {
        check_token(pk.rest)?;
    }

    Ok(())
}
