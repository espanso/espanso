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

use std::fs;
use std::process::Command;
use std::sync::Mutex;

use log::{info, warn};
use wininfo::Wininfo;

use crate::{AppInfo, AppInfoProvider};

struct WininfoState {
    wininfo: Wininfo,
    logged_backend: bool,
    warned_unavailable: bool,
}

pub(crate) struct WaylandWininfoAppInfoProvider {
    state: Mutex<WininfoState>,
}

pub(crate) struct WaylandNiriAppInfoProvider {}

fn empty_app_info() -> AppInfo {
    AppInfo {
        title: None,
        exec: None,
        class: None,
    }
}

fn non_empty(value: String) -> Option<String> {
    (!value.is_empty()).then_some(value)
}

fn resolve_class(wm_class: Option<String>, app_id: String) -> Option<String> {
    wm_class
        .filter(|value| !value.is_empty())
        .or_else(|| non_empty(app_id))
}

fn resolve_exec(pid: u32) -> Option<String> {
    fs::read_link(format!("/proc/{pid}/exe"))
        .ok()
        .map(|path| path.to_string_lossy().into_owned())
        .filter(|path| !path.is_empty())
}

// for KDE, wlroots compositors, and GNOME via wininfo
impl WaylandWininfoAppInfoProvider {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(WininfoState {
                wininfo: Wininfo::new(),
                logged_backend: false,
                warned_unavailable: false,
            }),
        }
    }
}

impl AppInfoProvider for WaylandWininfoAppInfoProvider {
    fn get_info(&self) -> AppInfo {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(window) = state.wininfo.active() else {
            if !state.logged_backend && !state.warned_unavailable {
                warn!(
                    "wininfo could not detect the active Wayland window; on GNOME install the Focused Window D-Bus or Window Calls extension"
                );
                state.warned_unavailable = true;
            }
            return empty_app_info();
        };

        if !state.logged_backend {
            info!(
                "WaylandWininfoAppInfoProvider active backend: {}",
                window.backend
            );
            state.logged_backend = true;
        }

        AppInfo {
            title: non_empty(window.title),
            exec: window.pid.and_then(resolve_exec),
            class: resolve_class(window.wm_class, window.app_id),
        }
    }
}

// for Niri
impl WaylandNiriAppInfoProvider {
    pub fn new() -> Self {
        Self {}
    }
}

impl AppInfoProvider for WaylandNiriAppInfoProvider {
    fn get_info(&self) -> AppInfo {
        if let Ok(out) = Command::new("niri")
            .arg("msg")
            .arg("focused-window")
            .output()
        {
            let txt = String::from_utf8(out.stdout).expect("Error decoding from utf8");

            let mut title = None;
            let mut class = None;
            let mut exec = None;

            for line in txt.lines() {
                let trimmed = line.trim();
                if let Some(rest) = trimmed.strip_prefix("Title:") {
                    title = Some(rest.trim().trim_matches('"').to_string());
                } else if let Some(rest) = trimmed.strip_prefix("App ID:") {
                    class = Some(rest.trim().trim_matches('"').to_string());
                } else if let Some(rest) = trimmed.strip_prefix("PID:") {
                    let pid_ = rest.trim().to_string();
                    exec = match Command::new("readlink")
                        .arg(format!("/proc/{pid_}/exe"))
                        .output()
                    {
                        Ok(out) => {
                            let mut __stdout = out.stdout;
                            if !__stdout.is_empty() {
                                __stdout.pop();
                            }
                            let exec_ =
                                String::from_utf8(__stdout).expect("Error decoding from utf8");
                            Some(exec_)
                        }
                        Err(_) => None,
                    }
                }
            }

            return AppInfo { title, exec, class };
        }
        empty_app_info()
    }
}

#[cfg(test)]
mod tests {
    use super::{non_empty, resolve_class, resolve_exec};

    #[test]
    fn non_empty_filters_blank_strings() {
        assert_eq!(non_empty(String::new()), None);
        assert_eq!(
            non_empty("firefox".to_string()),
            Some("firefox".to_string())
        );
    }

    #[test]
    fn resolve_class_prefers_wm_class_over_app_id() {
        assert_eq!(
            resolve_class(Some("Code".to_string()), "code".to_string()),
            Some("Code".to_string())
        );
        assert_eq!(
            resolve_class(Some(String::new()), "org.mozilla.firefox".to_string()),
            Some("org.mozilla.firefox".to_string())
        );
        assert_eq!(
            resolve_class(None, "kitty".to_string()),
            Some("kitty".to_string())
        );
        assert_eq!(resolve_class(None, String::new()), None);
    }

    #[test]
    fn resolve_exec_reads_current_process() {
        let exec = resolve_exec(std::process::id());
        assert!(exec.is_some());
        assert_eq!(resolve_exec(u32::MAX), None);
    }
}
