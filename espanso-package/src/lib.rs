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

use std::cmp::Ordering;
use std::path::{Component, Path};

use anyhow::{bail, Result};

mod archive;
#[macro_use]
mod logging;
mod manifest;
mod package;
mod provider;
mod resolver;
mod util;

pub use archive::{ArchivedPackage, Archiver, SaveOptions, StoredPackage};
pub use package::Package;
pub use provider::hub::{HubPackageIndex, HubPackageInfo};
pub use provider::{PackageProvider, PackageSpecifier, ProviderOptions};

const WINDOWS_RESERVED_DEVICE_STEMS: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Validates that `name` is a safe single-component package identifier suitable for
/// archive directory storage across POSIX and Windows filesystems.
pub fn validate_package_name(name: &str) -> std::result::Result<(), String> {
    if name.trim().is_empty() {
        return Err("Package name cannot be empty.".to_string());
    }
    if name.trim() != name {
        return Err("Package name cannot contain leading or trailing whitespace.".to_string());
    }
    if name == "."
        || name == ".."
        || name.starts_with('.')
        || name.ends_with('.')
        || name.contains("..")
        || name.chars().any(|c| {
            matches!(
                c,
                '/' | '\\' | '\0' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
            ) || c.is_control()
        })
    {
        return Err(
            "Package name must be a plain identifier without path separators, reserved characters, or control characters."
                .to_string(),
        );
    }

    let stem = name.split('.').next().unwrap_or(name);
    if WINDOWS_RESERVED_DEVICE_STEMS
        .iter()
        .any(|reserved| stem.eq_ignore_ascii_case(reserved))
    {
        return Err(format!(
            "Package name '{name}' uses a reserved device name."
        ));
    }

    let mut components = Path::new(name).components();
    if !matches!(
        (components.next(), components.next()),
        (Some(Component::Normal(_)), None)
    ) {
        return Err("Package name must be a single normal path component.".to_string());
    }

    Ok(())
}

/// Returns `true` if `candidate` represents a strictly newer version than `current`
/// using `natord::compare` after stripping an optional leading `'v'`/`'V'` prefix.
#[must_use]
pub fn is_newer_version(candidate: &str, current: &str) -> bool {
    let candidate = strip_version_prefix(candidate.trim());
    let current = strip_version_prefix(current.trim());

    if candidate.is_empty() {
        return false;
    }
    if current.is_empty() || current.eq_ignore_ascii_case("legacy") {
        return true;
    }

    natord::compare(candidate, current) == Ordering::Greater
}

fn strip_version_prefix(raw: &str) -> &str {
    if let Some(rest) = raw.strip_prefix(['v', 'V']) {
        if rest.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            return rest;
        }
    }
    raw
}

/// Fetches the Espanso Hub package index, using the cached index in `runtime_dir`
/// unless `force_update` is true or the cache has expired.
pub fn fetch_hub_index(runtime_dir: &Path, force_update: bool) -> Result<HubPackageIndex> {
    let provider = provider::hub::EspansoHubPackageProvider::new(runtime_dir, force_update);
    provider.get_index(force_update)
}

pub fn get_provider(
    package: &PackageSpecifier,
    runtime_dir: &Path,
    options: &ProviderOptions,
) -> Result<Box<dyn PackageProvider>> {
    if let Some(git_repo_url) = package.git_repo_url.as_deref() {
        if !package.use_native_git {
            let matches_known_hosts = if let Some(github_parts) =
                util::github::extract_github_url_parts(git_repo_url)
            {
                if let Some(repo_scheme) =
                    util::github::resolve_repo_scheme(github_parts, package.git_branch.as_deref())?
                {
                    return Ok(Box::new(provider::github::GitHubPackageProvider::new(
                        repo_scheme.author,
                        repo_scheme.name,
                        repo_scheme.branch,
                    )));
                }

                true
            } else if let Some(gitlab_parts) = util::gitlab::extract_gitlab_url_parts(git_repo_url)
            {
                if let Some(repo_scheme) =
                    util::gitlab::resolve_repo_scheme(gitlab_parts, package.git_branch.as_deref())?
                {
                    return Ok(Box::new(provider::gitlab::GitLabPackageProvider::new(
                        repo_scheme.author,
                        repo_scheme.name,
                        repo_scheme.branch,
                    )));
                }

                true
            } else {
                false
            };

            // Git repository seems to be in one of the known hosts, but the direct methods
            // couldn't retrieve its content. This might happen with private repos (as they are not
            // available to non-authenticated requests), so we check if a "git ls-remote" command
            // is able to access it.
            if matches_known_hosts && !util::git::is_private_repo(git_repo_url) {
                bail!(
                    "could not access repository: {}, make sure it exists and that you have the necessary access rights.",
                    git_repo_url
                );
            }
        }

        // Git repository is neither on Github or Gitlab
        // OR it's a private repository, which means we can't use the direct method
        // (because it's not authenticated)
        Ok(Box::new(provider::git::GitPackageProvider::new()))
    } else {
        // Download from the official espanso hub
        Ok(Box::new(provider::hub::EspansoHubPackageProvider::new(
            runtime_dir,
            options.force_index_update,
        )))
    }
}

pub fn get_archiver(package_dir: &Path) -> Result<Box<dyn Archiver>> {
    Ok(Box::new(archive::default::DefaultArchiver::new(
        package_dir,
    )))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use tempdir::TempDir;

    pub fn run_with_temp_dir(action: impl FnOnce(&Path)) {
        let tmp_dir = TempDir::new("espanso-package").unwrap();
        let tmp_path = tmp_dir.path();

        action(tmp_path);
    }

    #[test]
    fn validate_package_name_accepts_valid_names() {
        for valid in ["dummy-package", "pkg_1.2", "a", "console", "com0", "lpt10"] {
            assert!(
                validate_package_name(valid).is_ok(),
                "expected '{valid}' to be valid"
            );
        }
    }

    #[test]
    fn validate_package_name_rejects_invalid_and_traversal_names() {
        for invalid in [
            "",
            "   ",
            " pkg",
            "pkg ",
            ".",
            "..",
            ".hidden",
            "trailing.",
            "a..b",
            "../evil",
            "a/b",
            r"a\b",
            "bad\0name",
            "bad:name",
            "bad*name",
            "bad?name",
            "bad\"name",
            "bad<name",
            "bad>name",
            "bad|name",
            "bad\nname",
            "bad\tname",
            "bad\x07name",
        ] {
            assert!(
                validate_package_name(invalid).is_err(),
                "expected '{invalid:?}' to be rejected"
            );
        }
    }

    #[test]
    fn validate_package_name_rejects_windows_reserved_device_stems() {
        for reserved in [
            "con",
            "CON",
            "Con.yml",
            "prn",
            "PRN.txt",
            "aux",
            "nul",
            "NUL.tar",
            "com1",
            "COM9",
            "com5.old",
            "lpt1",
            "LPT9",
            "lpt2.json",
        ] {
            assert!(
                validate_package_name(reserved).is_err(),
                "expected reserved name '{reserved}' to be rejected"
            );
        }
    }

    #[test]
    fn is_newer_version_handles_natural_ordering_and_prefixes() {
        assert!(is_newer_version("0.10.0", "0.2.0"));
        assert!(is_newer_version("1.0.1", "1.0.0"));
        assert!(is_newer_version("v2.0.0", "1.9.9"));
        assert!(is_newer_version("V1.10.0", "v1.2.0"));
        assert!(is_newer_version(" 1.2.0 ", " 1.1.0 "));
        assert!(is_newer_version("1.0.0", "legacy"));
        assert!(is_newer_version("1.0.0", "LEGACY"));
        assert!(is_newer_version("1.0.0", ""));
        assert!(is_newer_version("ver2", "ver1"));

        assert!(!is_newer_version("1.0.0", "1.0.0"));
        assert!(!is_newer_version("v1.2.0", "1.2.0"));
        assert!(!is_newer_version("0.2.0", "0.10.0"));
        assert!(!is_newer_version("", "1.0.0"));
        assert!(!is_newer_version("ver1", "ver2"));
    }
}
