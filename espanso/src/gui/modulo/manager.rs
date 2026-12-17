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

use anyhow::Result;
use log::{error, info};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use thiserror::Error;

/// Name of the external UI executable used when espanso is compiled
/// without modulo. It must be placed next to the espanso executable.
const EXTERNAL_UI_NAME: &str = "espanso-ui";

pub struct ModuloManager {}

impl ModuloManager {
    pub fn new() -> Self {
        if !cfg!(feature = "modulo") {
            info!("this version of espanso doesn't come with modulo support, graphical features (such as Forms and Search) will be provided by the external '{EXTERNAL_UI_NAME}' executable, if available");
        }

        Self {}
    }

    /// Build the command that runs the given UI subcommand.
    ///
    /// With modulo, this is `espanso modulo <args>`. Without it, this is
    /// `<espanso dir>/espanso-ui <args>`.
    pub fn ui_command(args: &[&str]) -> Result<Command> {
        let exec_path = std::env::current_exe().expect("unable to obtain current exec path");

        let mut command = if cfg!(feature = "modulo") {
            let mut command = Command::new(exec_path);
            command.arg("modulo");
            command
        } else {
            let ui_path = external_ui_path(&exec_path);
            if !ui_path.is_file() {
                return Err(ModuloError::MissingExternalUI(ui_path).into());
            }
            Command::new(ui_path)
        };

        command.args(args);
        Ok(command)
    }

    pub fn spawn(&self, args: &[&str], body: &str) -> Result<()> {
        let mut command = Self::ui_command(args)?;
        command
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());

        crate::util::set_command_flags(&mut command);

        let child = command.spawn();

        match child {
            Ok(mut child) => {
                if let Some(stdin) = child.stdin.as_mut() {
                    match stdin.write_all(body.as_bytes()) {
                        Ok(()) => Ok(()),
                        Err(error) => Err(ModuloError::Error(error).into()),
                    }
                } else {
                    Err(ModuloError::StdinError.into())
                }
            }
            Err(error) => Err(ModuloError::Error(error).into()),
        }
    }

    pub fn invoke(&self, args: &[&str], body: &str) -> Result<String> {
        let mut command = Self::ui_command(args)?;
        command
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());

        crate::util::set_command_flags(&mut command);

        let child = command.spawn();

        match child {
            Ok(mut child) => {
                if let Some(stdin) = child.stdin.as_mut() {
                    match stdin.write_all(body.as_bytes()) {
                        Ok(()) => {
                            // Get the output
                            match child.wait_with_output() {
                                Ok(child_output) => {
                                    let output = String::from_utf8_lossy(&child_output.stdout);

                                    // Check also if the program reports an error
                                    let error = String::from_utf8_lossy(&child_output.stderr);
                                    if !error.is_empty() {
                                        error!("modulo reported an error: {error}");
                                    }

                                    if !child_output.status.success() {
                                        error!(
                                            "modulo exited with non-zero status code: {:?}",
                                            child_output.status.code()
                                        );
                                    }

                                    if output.trim().is_empty() {
                                        Err(ModuloError::EmptyOutput.into())
                                    } else {
                                        Ok(output.to_string())
                                    }
                                }
                                Err(error) => Err(ModuloError::Error(error).into()),
                            }
                        }
                        Err(error) => Err(ModuloError::Error(error).into()),
                    }
                } else {
                    Err(ModuloError::StdinError.into())
                }
            }
            Err(error) => Err(ModuloError::Error(error).into()),
        }
    }
}

/// Path of the external UI executable, located next to the espanso executable.
fn external_ui_path(espanso_exe: &Path) -> PathBuf {
    let dir = espanso_exe.parent().unwrap_or_else(|| Path::new("."));
    dir.join(format!(
        "{EXTERNAL_UI_NAME}{}",
        std::env::consts::EXE_SUFFIX
    ))
}

#[derive(Error, Debug)]
pub enum ModuloError {
    #[error("espanso is compiled without modulo, and the external UI was not found at {0:?}")]
    MissingExternalUI(PathBuf),

    #[error("modulo returned an empty output")]
    EmptyOutput,

    #[error("could not connect to modulo stdin")]
    StdinError,

    #[error("error occurred during modulo invocation")]
    Error(#[from] std::io::Error),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_ui_is_next_to_espanso() {
        let dir = std::env::temp_dir().join("espanso-test-dir");
        let exe = dir.join(format!("espanso{}", std::env::consts::EXE_SUFFIX));

        assert_eq!(
            external_ui_path(&exe),
            dir.join(format!("espanso-ui{}", std::env::consts::EXE_SUFFIX))
        );
    }
}
