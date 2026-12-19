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

use std::io::{BufRead, BufReader, Write};
use std::process::Stdio;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use super::{manager::ModuloManager, PROTOCOL_VERSION};

const WIZARD_ARGS: &[&str] = &["wizard", "-j", "-i", "-"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WizardPage {
    Welcome,
    MoveBundle,
    WrongEdition,
    AutoStart,
    AddToPath,
    Accessibility,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionType {
    X11,
    Wayland,
}

/// The first line that espanso sends to the wizard.
#[derive(Debug, Serialize, Deserialize)]
pub struct WizardRequest {
    protocol_version: u32,
    pub version: String,
    pub pages: Vec<WizardPage>,
    pub detected_session: Option<SessionType>,
}

impl WizardRequest {
    pub fn new(pages: Vec<WizardPage>, detected_session: Option<SessionType>) -> Self {
        Self {
            protocol_version: PROTOCOL_VERSION,
            version: crate::VERSION.to_string(),
            pages,
            detected_session,
        }
    }
}

/// What the wizard asks espanso to do, one per line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum WizardAction {
    SetAutoStart { enabled: bool },
    AddToPath,
    PromptAccessibility,
    CheckAccessibility,
    Complete,
}

/// The answer of espanso to each action, except `Complete`.
#[derive(Debug, Serialize, Deserialize)]
pub struct WizardReply {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

impl From<Result<()>> for WizardReply {
    fn from(result: Result<()>) -> Self {
        Self {
            ok: result.is_ok(),
            error: result.err().map(|err| format!("{err:#}")),
        }
    }
}

/// Open the wizard, and run the actions it asks for until it's closed.
///
/// Returns whether the user completed the wizard.
pub fn show_wizard(
    request: &WizardRequest,
    handler: impl FnMut(WizardAction) -> Result<()>,
) -> Result<bool> {
    let mut command = ModuloManager::ui_command(WIZARD_ARGS)?;
    command.stdin(Stdio::piped()).stdout(Stdio::piped());
    crate::util::set_command_flags(&mut command);

    let mut child = command.spawn()?;
    let stdin = child.stdin.take().context("missing stdin")?;
    let stdout = child.stdout.take().context("missing stdout")?;

    let result = run_actions(request, BufReader::new(stdout), stdin, handler);
    if result.is_err() {
        // The conversation is broken, so don't leave the window open
        let _ = child.kill();
    }
    let status = child.wait()?;

    let is_completed = result?;
    if !is_completed && !status.success() {
        bail!("the wizard failed: {}", status);
    }
    Ok(is_completed)
}

fn run_actions(
    request: &WizardRequest,
    reader: impl BufRead,
    mut writer: impl Write,
    mut handler: impl FnMut(WizardAction) -> Result<()>,
) -> Result<bool> {
    write_line(&mut writer, request)?;

    for line in reader.lines() {
        let result = match serde_json::from_str(&line?) {
            Ok(WizardAction::Complete) => {
                handler(WizardAction::Complete)?;
                return Ok(true);
            }
            Ok(action) => handler(action),
            Err(err) => Err(err).context("invalid action"),
        };

        if write_line(&mut writer, &WizardReply::from(result)).is_err() {
            // The user closed the wizard while the action was running
            break;
        }
    }

    Ok(false)
}

fn write_line(writer: &mut impl Write, value: &impl Serialize) -> Result<()> {
    let mut line = serde_json::to_string(value)?;
    line.push('\n');
    writer.write_all(line.as_bytes())?;
    writer.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::anyhow;
    use serde_json::{json, Value};

    /// Returns the result, the actions received by the handler, and the lines
    /// sent to the wizard.
    fn run(input: &str) -> (bool, Vec<WizardAction>, Vec<Value>) {
        let request = WizardRequest::new(
            vec![WizardPage::Welcome, WizardPage::AddToPath],
            Some(SessionType::X11),
        );
        let mut actions = Vec::new();
        let mut output = Vec::new();

        let is_completed = run_actions(&request, input.as_bytes(), &mut output, |action| {
            actions.push(action);
            match action {
                WizardAction::AddToPath => Err(anyhow!("denied").context("unable to add")),
                _ => Ok(()),
            }
        })
        .unwrap();

        let lines = String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        (is_completed, actions, lines)
    }

    #[test]
    fn wizard_follows_the_documented_protocol() {
        let (is_completed, actions, lines) = run(r#"{"action":"set_auto_start","enabled":true}
{"action":"add_to_path"}
{"action":"prompt_accessibility"}
{"action":"check_accessibility"}
{"action":"complete"}
"#);

        assert!(is_completed);
        assert_eq!(
            actions,
            [
                WizardAction::SetAutoStart { enabled: true },
                WizardAction::AddToPath,
                WizardAction::PromptAccessibility,
                WizardAction::CheckAccessibility,
                WizardAction::Complete,
            ]
        );
        assert_eq!(
            lines,
            [
                json!({
                    "protocol_version": 1,
                    "version": crate::VERSION,
                    "pages": ["welcome", "add_to_path"],
                    "detected_session": "x11",
                }),
                json!({ "ok": true }),
                json!({ "ok": false, "error": "unable to add: denied" }),
                json!({ "ok": true }),
                json!({ "ok": true }),
            ]
        );
    }

    #[test]
    fn closing_the_wizard_does_not_complete_it() {
        let (is_completed, actions, _) = run("{\"action\":\"check_accessibility\"}\n");

        assert!(!is_completed);
        assert_eq!(actions, [WizardAction::CheckAccessibility]);
    }

    #[test]
    fn invalid_actions_are_rejected_without_stopping() {
        let (is_completed, actions, lines) =
            run("{\"action\":\"unknown\"}\n{\"action\":\"complete\"}\n");

        assert!(is_completed);
        assert_eq!(actions, [WizardAction::Complete]);
        assert_eq!(lines[1]["ok"], false);
    }
}
