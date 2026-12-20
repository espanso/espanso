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
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use crossbeam::channel::Sender;
use espanso_engine::process::{
    CONTEXT_ITEM_DISABLE, CONTEXT_ITEM_ENABLE, CONTEXT_ITEM_EXIT, CONTEXT_ITEM_OPEN_CONFIG_FOLDER,
    CONTEXT_ITEM_OPEN_SEARCH, CONTEXT_ITEM_RELOAD, CONTEXT_ITEM_SECURE_INPUT_EXPLAIN,
    CONTEXT_ITEM_SECURE_INPUT_TRIGGER_WORKAROUND, CONTEXT_ITEM_SHOW_LOGS,
};
use espanso_ui::event::UIEvent;
use log::{error, warn};
use serde::{Deserialize, Serialize};

use super::{manager::ModuloManager, PROTOCOL_VERSION};

const TRAY_ARGS: &[&str] = &["tray", "-j", "-i", "-"];

/// A click on the icon takes the focus from the flyout, which closes it just before
/// espanso receives that click. Without this delay, the same click would open it again.
const REOPEN_DELAY: Duration = Duration::from_millis(300);

/// The second click of a double click must not close the flyout that the first one opened.
const DOUBLE_CLICK_TIME: Duration = Duration::from_millis(500);

#[derive(Debug, Serialize, Deserialize)]
pub struct TrayRequest {
    protocol_version: u32,
    pub version: String,
    pub enabled: bool,
    /// Name of the application currently holding macOS's `SecureInput`, or `None` if it's free.
    /// Optional field: older UIs, and UIs on other platforms, can ignore it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secure_input_app: Option<String>,
}

impl TrayRequest {
    pub fn new(enabled: bool, secure_input_app: Option<String>) -> Self {
        Self {
            protocol_version: PROTOCOL_VERSION,
            version: crate::VERSION.to_string(),
            enabled,
            secure_input_app,
        }
    }
}

/// What the flyout asks espanso to do, one per line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum TrayAction {
    Enable,
    Disable,
    OpenSearch,
    OpenConfigFolder,
    ShowLogs,
    Restart,
    Exit,
    /// Opens the Secure Input troubleshooting page.
    ExplainSecureInput,
    /// Runs `espanso workaround secure-input`.
    FixSecureInput,
}

impl TrayAction {
    /// The item of the native menu that does the same.
    fn context_item_id(self) -> u32 {
        match self {
            TrayAction::Enable => CONTEXT_ITEM_ENABLE,
            TrayAction::Disable => CONTEXT_ITEM_DISABLE,
            TrayAction::OpenSearch => CONTEXT_ITEM_OPEN_SEARCH,
            TrayAction::OpenConfigFolder => CONTEXT_ITEM_OPEN_CONFIG_FOLDER,
            TrayAction::ShowLogs => CONTEXT_ITEM_SHOW_LOGS,
            TrayAction::Restart => CONTEXT_ITEM_RELOAD,
            TrayAction::Exit => CONTEXT_ITEM_EXIT,
            TrayAction::ExplainSecureInput => CONTEXT_ITEM_SECURE_INPUT_EXPLAIN,
            TrayAction::FixSecureInput => CONTEXT_ITEM_SECURE_INPUT_TRIGGER_WORKAROUND,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Phase {
    Closed(Option<Instant>),
    Open(Instant),
    /// Espanso asked the flyout to close, so its exit code doesn't matter.
    Closing,
    /// The flyout failed, so the native menu has to replace it. The next click tries again.
    Failed,
}

#[derive(Debug, PartialEq, Eq)]
enum ClickResult {
    Open,
    Close,
    Ignore,
    ShowNativeMenu,
}

impl Phase {
    fn click(self, now: Instant) -> ClickResult {
        match self {
            Phase::Failed => ClickResult::ShowNativeMenu,
            Phase::Closing => ClickResult::Ignore,
            Phase::Closed(Some(at)) if now.duration_since(at) < REOPEN_DELAY => ClickResult::Ignore,
            Phase::Closed(_) => ClickResult::Open,
            Phase::Open(at) if now.duration_since(at) < DOUBLE_CLICK_TIME => ClickResult::Ignore,
            Phase::Open(_) => ClickResult::Close,
        }
    }
}

struct TrayState {
    phase: Phase,
    child: Option<Child>,
}

/// The flyout of the tray icon, shown by the external UI.
pub struct TrayFlyout {
    state: Arc<Mutex<TrayState>>,
    ui_event_sender: Sender<UIEvent>,
}

impl TrayFlyout {
    /// The actions of the user are sent to `ui_event_sender`, as clicks on the native menu.
    pub fn new(ui_event_sender: Sender<UIEvent>) -> Self {
        Self {
            state: Arc::new(Mutex::new(TrayState {
                phase: Phase::Closed(None),
                child: None,
            })),
            ui_event_sender,
        }
    }

    /// Handle a click on the icon, without waiting for the UI.
    ///
    /// Returns false if the native menu should be shown instead.
    pub fn handle_click(&self, enabled: bool, secure_input_app: Option<String>) -> bool {
        let mut state = lock(&self.state);
        match state.phase.click(Instant::now()) {
            ClickResult::Open => {
                if let Err(err) = self.open(&mut state, enabled, secure_input_app) {
                    error!("unable to open the tray flyout, using the native menu: {err:?}");
                    state.phase = Phase::Closed(None);
                    return false;
                }
            }
            ClickResult::Close => {
                state.phase = Phase::Closing;
                if let Some(child) = &mut state.child {
                    let _ = child.kill();
                }
            }
            ClickResult::Ignore => {}
            ClickResult::ShowNativeMenu => {
                state.phase = Phase::Closed(None);
                return false;
            }
        }
        true
    }

    fn open(
        &self,
        state: &mut TrayState,
        enabled: bool,
        secure_input_app: Option<String>,
    ) -> Result<()> {
        let body = serde_json::to_string(&TrayRequest::new(enabled, secure_input_app))?;

        let mut command = ModuloManager::ui_command(TRAY_ARGS)?;
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        crate::util::set_command_flags(&mut command);

        let mut child = command.spawn()?;
        let mut stdin = child.stdin.take().context("missing stdin")?;
        let stdout = child.stdout.take().context("missing stdout")?;
        let stderr = child.stderr.take().context("missing stderr")?;
        state.child = Some(child);
        state.phase = Phase::Open(Instant::now());

        std::thread::Builder::new()
            .name("tray-errors".to_string())
            .spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    error!("tray flyout reported an error: {line}");
                }
            })?;

        let shared_state = Arc::clone(&self.state);
        let sender = self.ui_event_sender.clone();
        std::thread::Builder::new()
            .name("tray-actions".to_string())
            .spawn(move || {
                if let Err(err) = stdin.write_all(body.as_bytes()) {
                    error!("unable to send the request to the tray flyout: {err}");
                }
                drop(stdin);

                let has_actions = forward_actions(BufReader::new(stdout), &sender);
                if !finish(&shared_state, has_actions) {
                    // Handle the click again, now with the native menu
                    let _ = sender.send(UIEvent::TrayIconClick);
                }
            })?;

        Ok(())
    }
}

/// Wait for the flyout, which has already closed its stdout. Returns false if it failed
/// before the user could choose something.
fn finish(state: &Mutex<TrayState>, has_actions: bool) -> bool {
    let child = lock(state).child.take();
    let status = child.map(|mut child| child.wait());

    let mut state = lock(state);
    let is_closing = matches!(state.phase, Phase::Closing);
    match status {
        Some(Ok(status)) if !status.success() && !is_closing && !has_actions => {
            warn!("the tray flyout failed, using the native menu: {status}");
            state.phase = Phase::Failed;
            false
        }
        _ => {
            state.phase = Phase::Closed(Some(Instant::now()));
            true
        }
    }
}

/// Returns whether the user chose something.
fn forward_actions(reader: impl BufRead, sender: &Sender<UIEvent>) -> bool {
    let mut has_actions = false;
    for line in reader.lines().map_while(Result::ok) {
        match serde_json::from_str::<TrayAction>(&line) {
            Ok(action) => {
                has_actions = true;
                let _ = sender.send(UIEvent::ContextMenuClick(action.context_item_id()));
            }
            Err(err) => error!("invalid action from the tray flyout: {err}"),
        }
    }
    has_actions
}

fn lock(state: &Mutex<TrayState>) -> MutexGuard<'_, TrayState> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossbeam::channel::unbounded;
    use serde_json::json;

    #[test]
    fn request_follows_the_documented_protocol() {
        assert_eq!(
            serde_json::to_value(TrayRequest::new(true, None)).unwrap(),
            json!({ "protocol_version": 1, "version": crate::VERSION, "enabled": true })
        );
    }

    #[test]
    fn request_includes_the_secure_input_app_when_present() {
        assert_eq!(
            serde_json::to_value(TrayRequest::new(true, Some("1Password".to_string()))).unwrap(),
            json!({
                "protocol_version": 1,
                "version": crate::VERSION,
                "enabled": true,
                "secure_input_app": "1Password",
            })
        );
    }

    #[test]
    fn actions_are_clicks_on_the_native_menu() {
        let input = r#"{"action":"enable"}
{"action":"disable"}
{"action":"unknown"}
{"action":"open_search"}
{"action":"open_config_folder"}
{"action":"show_logs"}
{"action":"restart"}
{"action":"exit"}
{"action":"explain_secure_input"}
{"action":"fix_secure_input"}
"#;
        let (sender, receiver) = unbounded();

        assert!(forward_actions(input.as_bytes(), &sender));
        assert!(!forward_actions("".as_bytes(), &sender));

        assert_eq!(
            receiver.try_iter().collect::<Vec<_>>(),
            [
                CONTEXT_ITEM_ENABLE,
                CONTEXT_ITEM_DISABLE,
                CONTEXT_ITEM_OPEN_SEARCH,
                CONTEXT_ITEM_OPEN_CONFIG_FOLDER,
                CONTEXT_ITEM_SHOW_LOGS,
                CONTEXT_ITEM_RELOAD,
                CONTEXT_ITEM_EXIT,
                CONTEXT_ITEM_SECURE_INPUT_EXPLAIN,
                CONTEXT_ITEM_SECURE_INPUT_TRIGGER_WORKAROUND,
            ]
            .map(UIEvent::ContextMenuClick)
        );
    }

    #[test]
    fn clicking_the_icon_toggles_the_flyout() {
        let start = Instant::now();
        let soon = start + Duration::from_millis(100);
        let later = start + Duration::from_secs(2);

        assert_eq!(Phase::Closed(None).click(start), ClickResult::Open);
        assert_eq!(Phase::Open(start).click(soon), ClickResult::Ignore);
        assert_eq!(Phase::Open(start).click(later), ClickResult::Close);
        assert_eq!(Phase::Closing.click(later), ClickResult::Ignore);
        assert_eq!(Phase::Closed(Some(start)).click(soon), ClickResult::Ignore);
        assert_eq!(Phase::Closed(Some(start)).click(later), ClickResult::Open);
        assert_eq!(Phase::Failed.click(later), ClickResult::ShowNativeMenu);
    }
}
