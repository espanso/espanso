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

use anyhow::{bail, Result};
use std::process::Command;

pub(crate) fn validate_git_input(value: &str, field_name: &str) -> Result<()> {
    if value.is_empty() {
        bail!("{} cannot be empty", field_name);
    }
    if value.starts_with('-') {
        bail!("{} cannot start with '-'", field_name);
    }
    if value.chars().any(|c| c.is_whitespace() || c.is_control()) {
        bail!(
            "{} cannot contain whitespace or control characters",
            field_name
        );
    }
    Ok(())
}

fn build_ls_remote_args(url: &str) -> Result<[&str; 3]> {
    validate_git_input(url, "git repository URL")?;
    Ok(["ls-remote", "--", url])
}

pub fn is_private_repo(url: &str) -> bool {
    let Ok(args) = build_ls_remote_args(url) else {
        return false;
    };

    if let Ok(output) = Command::new("git").args(args).output() {
        if output.status.success() {
            return true;
        }
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ls_remote_args_include_double_dash_separator() {
        let args = build_ls_remote_args("https://github.com/espanso/espanso.git").unwrap();
        assert_eq!(
            args,
            ["ls-remote", "--", "https://github.com/espanso/espanso.git"]
        );
    }

    #[test]
    fn ls_remote_rejects_option_injection_and_invalid_urls() {
        for bad in [
            "",
            "-u",
            "--upload-pack=evil",
            "https://example.com/repo with space",
            "https://example.com/repo\nline",
            "https://example.com/repo\0null",
        ] {
            assert!(
                build_ls_remote_args(bad).is_err(),
                "expected '{bad:?}' to be rejected"
            );
            assert!(!is_private_repo(bad));
        }
    }
}
