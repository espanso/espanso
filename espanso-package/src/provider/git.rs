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

use super::PackageProvider;
use crate::{
    package::DefaultPackage, resolver::resolve_package, util::git::validate_git_input, Package,
    PackageSpecifier,
};
use anyhow::{anyhow, bail, Context, Result};
use std::{path::Path, process::Command};

pub struct GitPackageProvider {}

impl GitPackageProvider {
    pub fn new() -> Self {
        Self {}
    }

    fn is_git_installed() -> bool {
        if let Ok(output) = Command::new("git").arg("--version").output() {
            if output.status.success() {
                return true;
            }
        }

        false
    }

    fn build_clone_args<'a>(
        dest_dir: &'a str,
        repo_url: &'a str,
        repo_branch: Option<&'a str>,
    ) -> Result<Vec<&'a str>> {
        validate_git_input(repo_url, "git repository URL")?;

        let mut args = vec!["clone"];

        if let Some(branch) = repo_branch {
            validate_git_input(branch, "git branch")?;
            args.push("-b");
            args.push(branch);
        }

        args.push("--");
        args.push(repo_url);
        args.push(dest_dir);

        Ok(args)
    }

    fn clone_repo(dest_dir: &Path, repo_url: &str, repo_branch: Option<&str>) -> Result<()> {
        let dest_dir_str = dest_dir.to_string_lossy();
        let args = Self::build_clone_args(dest_dir_str.as_ref(), repo_url, repo_branch)?;

        let output = Command::new("git")
            .args(args)
            .output()
            .context("git command reported error")?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            bail!("git command exited with non-zero status: {}", stderr);
        }
        Ok(())
    }
}

impl PackageProvider for GitPackageProvider {
    fn name(&self) -> String {
        "git".to_string()
    }

    fn download(&self, package: &PackageSpecifier) -> Result<Box<dyn Package>> {
        if !Self::is_git_installed() {
            bail!("unable to invoke 'git' command, please make sure it is installed and visible in PATH");
        }

        let repo_url = package
            .git_repo_url
            .as_deref()
            .ok_or_else(|| anyhow!("missing git repository url"))?;
        let repo_branch = package.git_branch.as_deref();

        let temp_dir = tempdir::TempDir::new("espanso-package-download")?;

        Self::clone_repo(temp_dir.path(), repo_url, repo_branch)?;

        let resolved_package =
            resolve_package(temp_dir.path(), &package.name, package.version.as_deref())?;

        let package = DefaultPackage::new(
            resolved_package.manifest,
            temp_dir,
            resolved_package.base_dir,
        );

        Ok(Box::new(package))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clone_args_place_double_dash_before_repo_url() {
        let args = GitPackageProvider::build_clone_args(
            "/tmp/dest",
            "https://github.com/espanso/dummy.git",
            Some("main"),
        )
        .unwrap();
        assert_eq!(
            args,
            vec![
                "clone",
                "-b",
                "main",
                "--",
                "https://github.com/espanso/dummy.git",
                "/tmp/dest",
            ]
        );

        let no_branch = GitPackageProvider::build_clone_args(
            "/tmp/dest",
            "https://github.com/espanso/dummy.git",
            None,
        )
        .unwrap();
        assert_eq!(
            no_branch,
            vec![
                "clone",
                "--",
                "https://github.com/espanso/dummy.git",
                "/tmp/dest",
            ]
        );
    }

    #[test]
    fn clone_rejects_option_injection_in_url_and_branch() {
        for bad_url in [
            "",
            "-u",
            "--upload-pack=evil",
            "https://example.com/a b",
            "https://example.com/a\tb",
            "https://example.com/a\x00b",
        ] {
            assert!(
                GitPackageProvider::build_clone_args("/tmp/dest", bad_url, None).is_err(),
                "expected url '{bad_url:?}' to be rejected"
            );
            assert!(
                GitPackageProvider::clone_repo(Path::new("/tmp/dest"), bad_url, None).is_err(),
                "expected clone_repo url '{bad_url:?}' to be rejected"
            );
        }

        for bad_branch in ["", "-f", "--orphan", "main branch", "main\n", "main\x1b"] {
            assert!(
                GitPackageProvider::build_clone_args(
                    "/tmp/dest",
                    "https://github.com/espanso/dummy.git",
                    Some(bad_branch),
                )
                .is_err(),
                "expected branch '{bad_branch:?}' to be rejected"
            );
            assert!(
                GitPackageProvider::clone_repo(
                    Path::new("/tmp/dest"),
                    "https://github.com/espanso/dummy.git",
                    Some(bad_branch),
                )
                .is_err(),
                "expected clone_repo branch '{bad_branch:?}' to be rejected"
            );
        }
    }
}
