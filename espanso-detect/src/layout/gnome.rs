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

use log::error;
use regex::Regex;
use std::path::PathBuf;
use std::process::Command;
use std::sync::LazyLock;

static LAYOUT_EXTRACT_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[\('.*?', '(.*?)'\)").unwrap());

pub fn get_active_layout() -> Option<String> {
    match Command::new("gsettings")
        .arg("get")
        .arg("org.gnome.desktop.input-sources")
        .arg("mru-sources")
        .output()
    {
        Ok(output) => parse_mru_sources(&String::from_utf8_lossy(&output.stdout)),
        Err(err) => {
            error!(
                "unable to retrieve current keyboard layout with 'gsettings': {}",
                err
            );
            None
        }
    }
}

fn parse_mru_sources(output: &str) -> Option<String> {
    let captures = LAYOUT_EXTRACT_REGEX.captures(output)?;
    let source = captures.get(1)?.as_str();
    // GNOME names a source with a variant as `layout+variant` (e.g. `us+intl`),
    // which xkbcommon would read as two layouts. `layout(variant)` is the form
    // it accepts in the layout field.
    match source.split_once('+') {
        Some((layout, variant)) => Some(format!("{layout}({variant})")),
        None => Some(source.to_string()),
    }
}

pub fn is_gnome() -> bool {
    let target_session_file = PathBuf::from("/usr/bin/gnome-session");
    target_session_file.exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_mru_sources_plain_layout() {
        assert_eq!(
            parse_mru_sources("[('xkb', 'us'), ('xkb', 'it')]\n"),
            Some("us".to_string())
        );
    }

    #[test]
    fn parse_mru_sources_layout_with_variant() {
        assert_eq!(
            parse_mru_sources("[('xkb', 'us+intl'), ('xkb', 'us')]\n"),
            Some("us(intl)".to_string())
        );
    }

    #[test]
    fn parse_mru_sources_empty() {
        assert_eq!(parse_mru_sources("@a(ss) []\n"), None);
    }
}
