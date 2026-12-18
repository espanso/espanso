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

use std::io::Write;
use std::process::{Child, Stdio};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use super::{manager::ModuloManager, PROTOCOL_VERSION};

const WELCOME_ARGS: &[&str] = &["welcome", "-j", "-i", "-"];

/// What espanso sends to the welcome window.
#[derive(Debug, Serialize, Deserialize)]
pub struct WelcomeRequest {
    protocol_version: u32,
    pub is_already_running: bool,
}

impl WelcomeRequest {
    pub fn new(is_already_running: bool) -> Self {
        Self {
            protocol_version: PROTOCOL_VERSION,
            is_already_running,
        }
    }
}

/// Open the welcome window, without waiting for it to be closed.
pub fn show_welcome(request: &WelcomeRequest) -> Result<Child> {
    let body = serde_json::to_string(request)?;

    let mut command = ModuloManager::ui_command(WELCOME_ARGS)?;
    command.stdin(Stdio::piped());
    crate::util::set_command_flags(&mut command);

    let mut child = command.spawn()?;
    // The request is small, so the window can't block espanso while reading it
    let mut stdin = child.stdin.take().context("missing stdin")?;
    stdin.write_all(body.as_bytes())?;

    Ok(child)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn welcome_request_follows_the_documented_protocol() {
        assert_eq!(
            serde_json::to_value(WelcomeRequest::new(true)).unwrap(),
            json!({ "protocol_version": 1, "is_already_running": true })
        );
    }
}
