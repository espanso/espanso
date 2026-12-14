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

use std::fmt::Write as _;

use serde_norway::value::TaggedValue;
use serde_norway::{Mapping, Value};

use super::super::{YAMLMatch, YAMLVariable};

/// Format a `YAMLMatch` as a YAML sequence item indented by `indent` spaces.
pub fn format_yaml_match(entry: &YAMLMatch, indent: usize) -> String {
    let mut lines: Vec<String> = Vec::new();
    let pad = " ".repeat(indent);
    let field_indent = indent + 2;

    if let Some(label) = &entry.label {
        push_scalar_field(&mut lines, "label", label, field_indent);
    }

    let triggers = entry.all_triggers();
    if triggers.len() == 1 {
        push_scalar_field(&mut lines, "trigger", triggers[0], field_indent);
    } else if triggers.len() > 1 {
        lines.push(format!("{pad}  triggers:"));
        for t in triggers {
            lines.push(format!("{pad}    - {}", format_scalar(t)));
        }
    }

    if let Some(regex) = &entry.regex {
        push_scalar_field(&mut lines, "regex", regex, field_indent);
    }

    if let Some(replace) = &entry.replace {
        push_text_field(&mut lines, "replace", replace, field_indent);
    }

    if let Some(markdown) = &entry.markdown {
        push_text_field(&mut lines, "markdown", markdown, field_indent);
    }

    if let Some(html) = &entry.html {
        push_text_field(&mut lines, "html", html, field_indent);
    }

    if let Some(form) = &entry.form {
        push_text_field(&mut lines, "form", form, field_indent);
    }

    if let Some(image_path) = &entry.image_path {
        push_scalar_field(&mut lines, "image_path", image_path, field_indent);
    }

    if let Some(word) = entry.word {
        lines.push(format!("{pad}  word: {word}"));
    }
    if let Some(left_word) = entry.left_word {
        lines.push(format!("{pad}  left_word: {left_word}"));
    }
    if let Some(right_word) = entry.right_word {
        lines.push(format!("{pad}  right_word: {right_word}"));
    }
    if let Some(propagate_case) = entry.propagate_case {
        lines.push(format!("{pad}  propagate_case: {propagate_case}"));
    }
    if let Some(uppercase_style) = &entry.uppercase_style {
        push_scalar_field(&mut lines, "uppercase_style", uppercase_style, field_indent);
    }
    if let Some(force_mode) = &entry.force_mode {
        push_scalar_field(&mut lines, "force_mode", force_mode, field_indent);
    }
    if let Some(force_clipboard) = entry.force_clipboard {
        lines.push(format!("{pad}  force_clipboard: {force_clipboard}"));
    }
    if let Some(paragraph) = entry.paragraph {
        lines.push(format!("{pad}  paragraph: {paragraph}"));
    }

    if let Some(search_terms) = &entry.search_terms {
        if !search_terms.is_empty() {
            lines.push(format!("{pad}  search_terms:"));
            for term in search_terms {
                lines.push(format!("{pad}    - {}", format_scalar(term)));
            }
        }
    }

    if let Some(form_fields) = &entry.form_fields {
        if !form_fields.is_empty() {
            lines.push(format!("{pad}  form_fields:"));
            push_mapping_entries(&mut lines, form_fields, field_indent + 2);
        }
    }

    if let Some(vars) = &entry.vars {
        if !vars.is_empty() {
            lines.push(format!("{pad}  vars:"));
            for var in vars {
                push_yaml_var(&mut lines, var, field_indent + 2);
            }
        }
    }

    if lines.is_empty() {
        return format!("{pad}- {{}}\n");
    }

    // Replace the leading 2 spaces of the first field with `- ` so `- key: val` aligns cleanly.
    let first_trimmed = lines[0][field_indent..].to_string();
    lines[0] = format!("{pad}- {first_trimmed}");

    let mut out = lines.join("\n");
    out.push('\n');
    out
}

fn push_scalar_field(lines: &mut Vec<String>, key: &str, value: &str, indent: usize) {
    let pad = " ".repeat(indent);
    lines.push(format!("{pad}{key}: {}", format_scalar(value)));
}

fn push_text_field(lines: &mut Vec<String>, key: &str, value: &str, indent: usize) {
    if should_use_literal_block(value) {
        let pad = " ".repeat(indent);
        let body_pad = " ".repeat(indent + 2);
        let chomp = if value.ends_with('\n') { "" } else { "-" };

        let first_non_empty_starts_with_space = value
            .split('\n')
            .find(|l| !l.is_empty())
            .is_some_and(|l| l.starts_with(' ') || l.starts_with('\t'));
        let indent_indicator = if first_non_empty_starts_with_space {
            "2"
        } else {
            ""
        };

        lines.push(format!("{pad}{key}: |{chomp}{indent_indicator}"));

        let body = value.strip_suffix('\n').unwrap_or(value);
        for body_line in body.split('\n') {
            if body_line.is_empty() {
                lines.push(String::new());
            } else {
                lines.push(format!("{body_pad}{body_line}"));
            }
        }
    } else {
        push_scalar_field(lines, key, value, indent);
    }
}

fn should_use_literal_block(value: &str) -> bool {
    value.contains('\n')
        && !value.contains('\r')
        && !value.ends_with("\n\n")
        && !value.trim_matches('\n').is_empty()
        && !value
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t')
}

fn push_yaml_var(lines: &mut Vec<String>, var: &YAMLVariable, indent: usize) {
    let pad = " ".repeat(indent);
    let field_pad = " ".repeat(indent + 2);
    lines.push(format!("{pad}- name: {}", format_scalar(&var.name)));
    lines.push(format!("{field_pad}type: {}", format_scalar(&var.var_type)));

    if !var.params.is_empty() {
        lines.push(format!("{field_pad}params:"));
        push_mapping_entries(lines, &var.params, indent + 4);
    }

    if let Some(inject_vars) = var.inject_vars {
        lines.push(format!("{field_pad}inject_vars: {inject_vars}"));
    }

    if !var.depends_on.is_empty() {
        lines.push(format!("{field_pad}depends_on:"));
        for dep in &var.depends_on {
            lines.push(format!("{field_pad}  - {}", format_scalar(dep)));
        }
    }
}

fn push_mapping_entries(lines: &mut Vec<String>, mapping: &Mapping, indent: usize) {
    for (k, v) in mapping {
        let key_str = match k {
            Value::String(s) => format_scalar(s),
            other => format_inline_scalar_value(other),
        };
        push_key_value(lines, &key_str, v, indent);
    }
}

pub(crate) fn push_key_value(
    lines: &mut Vec<String>,
    formatted_key: &str,
    value: &Value,
    indent: usize,
) {
    let pad = " ".repeat(indent);
    match value {
        Value::Null => lines.push(format!("{pad}{formatted_key}: null")),
        Value::Bool(b) => lines.push(format!("{pad}{formatted_key}: {b}")),
        Value::Number(n) => lines.push(format!("{pad}{formatted_key}: {n}")),
        Value::String(s) => push_text_field(lines, formatted_key, s, indent),
        Value::Sequence(seq) => {
            if seq.is_empty() {
                lines.push(format!("{pad}{formatted_key}: []"));
            } else {
                lines.push(format!("{pad}{formatted_key}:"));
                push_sequence_items(lines, seq, indent + 2);
            }
        }
        Value::Mapping(map) => {
            if map.is_empty() {
                lines.push(format!("{pad}{formatted_key}: {{}}"));
            } else {
                lines.push(format!("{pad}{formatted_key}:"));
                push_mapping_entries(lines, map, indent + 2);
            }
        }
        Value::Tagged(tagged) => {
            push_tagged_value(lines, &format!("{pad}{formatted_key}:"), tagged, indent);
        }
    }
}

fn push_sequence_items(lines: &mut Vec<String>, seq: &[Value], indent: usize) {
    let pad = " ".repeat(indent);
    for item in seq {
        match item {
            Value::Null => lines.push(format!("{pad}- null")),
            Value::Bool(b) => lines.push(format!("{pad}- {b}")),
            Value::Number(n) => lines.push(format!("{pad}- {n}")),
            Value::String(s) => lines.push(format!("{pad}- {}", format_scalar(s))),
            Value::Sequence(inner) => {
                if inner.is_empty() {
                    lines.push(format!("{pad}- []"));
                } else {
                    lines.push(format!("{pad}-"));
                    push_sequence_items(lines, inner, indent + 2);
                }
            }
            Value::Mapping(map) => {
                if map.is_empty() {
                    lines.push(format!("{pad}- {{}}"));
                } else {
                    let mut sub_lines = Vec::new();
                    push_mapping_entries(&mut sub_lines, map, indent + 2);
                    let first_trimmed = sub_lines[0][indent + 2..].to_string();
                    sub_lines[0] = format!("{pad}- {first_trimmed}");
                    lines.extend(sub_lines);
                }
            }
            Value::Tagged(tagged) => {
                push_tagged_value(lines, &format!("{pad}-"), tagged, indent);
            }
        }
    }
}

fn push_tagged_value(lines: &mut Vec<String>, prefix: &str, tagged: &TaggedValue, indent: usize) {
    let rendered = serde_norway::to_string(tagged).unwrap_or_else(|_| "null".to_string());
    let trimmed = rendered.trim();
    let mut rendered_lines = trimmed.lines();
    if let Some(first) = rendered_lines.next() {
        lines.push(format!("{prefix} {first}"));
        let cont_pad = " ".repeat(indent + 2);
        for cont in rendered_lines {
            if cont.is_empty() {
                lines.push(String::new());
            } else {
                lines.push(format!("{cont_pad}{cont}"));
            }
        }
    } else {
        lines.push(format!("{prefix} null"));
    }
}

fn format_inline_scalar_value(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => format_scalar(s),
        other => serde_norway::to_string(other)
            .map_or_else(|_| "null".to_string(), |s| s.trim().to_string()),
    }
}

/// Format a YAML scalar string, quoting whenever required for safe round-tripping
/// under strict `serde_norway` / libyaml parsing.
pub(crate) fn format_scalar(s: &str) -> String {
    if !needs_quoting(s) {
        return s.to_string();
    }

    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            c if c.is_control() => {
                let code = c as u32;
                if code <= 0xFF {
                    let _ = write!(out, "\\x{code:02x}");
                } else if code <= 0xFFFF {
                    let _ = write!(out, "\\u{code:04x}");
                } else {
                    let _ = write!(out, "\\U{code:08x}");
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn needs_quoting(s: &str) -> bool {
    if s.is_empty() {
        return true;
    }
    if s.starts_with(char::is_whitespace) || s.ends_with(char::is_whitespace) {
        return true;
    }
    if s.chars().any(char::is_control) {
        return true;
    }

    if let Some(first) = s.chars().next() {
        if matches!(
            first,
            ':' | '>'
                | '|'
                | '['
                | '{'
                | '&'
                | '*'
                | '!'
                | '?'
                | '-'
                | '%'
                | '@'
                | '`'
                | '#'
                | '\''
                | '"'
                | ','
                | ']'
                | '}'
        ) {
            return true;
        }
    }

    if s.contains(": ") || s.contains(":\t") || s.ends_with(':') {
        return true;
    }
    if s.contains(" #") || s.contains("\t#") {
        return true;
    }
    if s == "---" || s == "..." {
        return true;
    }

    let lower = s.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "null"
            | "~"
            | "true"
            | "false"
            | "yes"
            | "no"
            | "on"
            | "off"
            | "y"
            | "n"
            | ".inf"
            | "+.inf"
            | "-.inf"
            | ".nan"
    ) {
        return true;
    }

    // Verify serde_norway parses the bare string back as the exact same String.
    !matches!(serde_norway::from_str::<Value>(s), Ok(Value::String(ref parsed)) if parsed == s)
}

#[cfg(test)]
mod tests {
    use super::{format_yaml_match, push_key_value};
    use crate::edit::{YAMLMatch, YAMLMatchGroup, YAMLVariable};
    use serde_norway::value::{Tag, TaggedValue};
    use serde_norway::{Mapping, Value};

    fn basic_match(trigger: &str, replace: &str) -> YAMLMatch {
        YAMLMatch {
            trigger: Some(trigger.to_string()),
            replace: Some(replace.to_string()),
            ..Default::default()
        }
    }

    #[test]
    fn special_character_triggers_round_trip_safely() {
        for special in [
            ":->", ":>-", ":-)", "true", "false", "null", "yes", "no", "123", "-dash", "#hash",
            "a: b", " leading",
        ] {
            let m = basic_match(special, "value");
            let formatted = format_yaml_match(&m, 2);
            let doc = format!("matches:\n{formatted}");
            let parsed = YAMLMatchGroup::parse_from_str(&doc)
                .unwrap_or_else(|e| panic!("failed for {special:?} in {doc:?}: {e}"));
            let got = parsed.matches.unwrap().remove(0).trigger.unwrap();
            assert_eq!(got, special, "round-trip mismatch for {special:?}");
        }
    }

    #[test]
    fn multiline_literal_block_and_trailing_newlines_round_trip_p0_3() {
        let mut m = basic_match(":multi", "line one\nline two\n");
        m.markdown = Some("# Heading\n- bullet\n".to_string());
        let formatted = format_yaml_match(&m, 2);
        assert!(formatted.contains("replace: |\n"));
        assert!(formatted.contains("markdown: |\n"));

        let doc = format!("matches:\n{formatted}");
        let parsed = YAMLMatchGroup::parse_from_str(&doc).unwrap();
        let got = parsed.matches.unwrap().remove(0);
        assert_eq!(got.replace.as_deref(), Some("line one\nline two\n"));
        assert_eq!(got.markdown.as_deref(), Some("# Heading\n- bullet\n"));

        // Without trailing newline uses |-
        let m_no_nl = basic_match(":no_nl", "  indented\nplain");
        let doc2 = format!("matches:\n{}", format_yaml_match(&m_no_nl, 2));
        let parsed2 = YAMLMatchGroup::parse_from_str(&doc2).unwrap();
        assert_eq!(
            parsed2.matches.unwrap()[0].replace.as_deref(),
            Some("  indented\nplain")
        );

        // Multi-trailing-newline uses double-quoted scalar so following blank separator lines
        // are never absorbed into a `|+` block scalar.
        let m_multi_nl = basic_match(":two_nl", "hello\n\n");
        let formatted_nl = format_yaml_match(&m_multi_nl, 2);
        assert!(!formatted_nl.contains("|+"));
        assert!(formatted_nl.contains(r#""hello\n\n""#));
        let doc3 =
            format!("matches:\n{formatted_nl}\n  - trigger: \":next\"\n    replace: \"ok\"\n");
        let parsed3 = YAMLMatchGroup::parse_from_str(&doc3).unwrap();
        let matches3 = parsed3.matches.unwrap();
        assert_eq!(matches3[0].replace.as_deref(), Some("hello\n\n"));
        assert_eq!(matches3[1].replace.as_deref(), Some("ok"));
    }

    #[test]
    fn format_yaml_match_prefers_single_trigger_and_omits_empty() {
        let mut m = basic_match(":one", "two");
        m.trigger = None;
        m.triggers = Some(vec![":one".to_string()]);
        let s = format_yaml_match(&m, 2);
        assert!(s.contains("trigger: \":one\""));
        assert!(!s.contains("triggers:"));
        assert!(!s.contains("word:"));
        assert!(!s.contains("vars:"));

        m.triggers = Some(vec![":one".to_string(), ":uno".to_string()]);
        let s_multi = format_yaml_match(&m, 2);
        assert!(s_multi.contains("triggers:\n"));
        assert!(s_multi.contains("    - \":one\"\n"));
        assert!(s_multi.contains("    - \":uno\"\n"));
    }

    #[test]
    fn format_yaml_match_all_fields_round_trip() {
        let mut params = Mapping::new();
        params.insert(
            Value::String("cmd".to_string()),
            Value::String("echo :->".to_string()),
        );
        let mut form_fields = Mapping::new();
        let mut name_cfg = Mapping::new();
        name_cfg.insert(Value::String("multiline".to_string()), Value::Bool(true));
        form_fields.insert(Value::String("name".to_string()), Value::Mapping(name_cfg));

        let full = YAMLMatch {
            label: Some("Full match".to_string()),
            trigger: None,
            triggers: Some(vec![":full".to_string(), ":all".to_string()]),
            regex: Some("(?P<x>\\d+)".to_string()),
            replace: Some("Hi [[name]] {{out}}".to_string()),
            image_path: Some("/tmp/img.png".to_string()),
            form: Some("Name:\n[[name]]\n".to_string()),
            form_fields: Some(form_fields),
            vars: Some(vec![YAMLVariable {
                name: "out".to_string(),
                var_type: "shell".to_string(),
                params,
                inject_vars: Some(false),
                depends_on: vec!["dep1".to_string()],
            }]),
            word: Some(true),
            left_word: Some(true),
            right_word: Some(false),
            propagate_case: Some(true),
            uppercase_style: Some("capitalize_words".to_string()),
            force_clipboard: Some(true),
            force_mode: Some("clipboard".to_string()),
            markdown: Some("**bold**".to_string()),
            paragraph: Some(true),
            html: Some("<b>hi</b>".to_string()),
            search_terms: Some(vec!["alpha".to_string(), ":beta".to_string()]),
        };

        let formatted = format_yaml_match(&full, 2);
        let doc = format!("matches:\n{formatted}");
        let parsed = YAMLMatchGroup::parse_from_str(&doc).unwrap();
        let got = parsed.matches.unwrap().remove(0);

        assert_eq!(got.label.as_deref(), Some("Full match"));
        assert_eq!(
            got.triggers,
            Some(vec![":full".to_string(), ":all".to_string()])
        );
        assert_eq!(got.regex.as_deref(), Some("(?P<x>\\d+)"));
        assert_eq!(got.word, Some(true));
        assert_eq!(got.left_word, Some(true));
        assert_eq!(got.right_word, Some(false));
        assert_eq!(got.propagate_case, Some(true));
        assert_eq!(got.uppercase_style.as_deref(), Some("capitalize_words"));
        assert_eq!(got.force_clipboard, Some(true));
        assert_eq!(got.force_mode.as_deref(), Some("clipboard"));
        assert_eq!(got.paragraph, Some(true));
        assert_eq!(got.image_path.as_deref(), Some("/tmp/img.png"));
        assert_eq!(
            got.search_terms,
            Some(vec!["alpha".to_string(), ":beta".to_string()])
        );
        assert_eq!(got.vars.as_ref().map(Vec::len), Some(1));
        assert_eq!(
            got.vars.as_ref().unwrap()[0].depends_on,
            vec!["dep1".to_string()]
        );
    }

    #[test]
    fn tagged_multiline_value_indents_continuation_lines() {
        let mut inner = Mapping::new();
        inner.insert(Value::String("a".to_string()), Value::Number(1.into()));
        inner.insert(Value::String("b".to_string()), Value::Number(2.into()));
        let tagged = Value::Tagged(Box::new(TaggedValue {
            tag: Tag::new("!custom"),
            value: Value::Mapping(inner),
        }));

        let mut lines = Vec::new();
        push_key_value(&mut lines, "extra", &tagged, 2);
        let rendered = format!("{}\n", lines.join("\n"));
        assert_eq!(rendered, "  extra: !custom\n    a: 1\n    b: 2\n");
        let parsed: Mapping = serde_norway::from_str(&rendered).unwrap();
        assert!(parsed.contains_key(Value::String("extra".to_string())));
    }
}
