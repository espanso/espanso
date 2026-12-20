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

use std::sync::Arc;

use espanso_ui::{icons::TrayIcon, UIRemote};

use espanso_engine::{dispatch::IconHandler, event::ui::IconStatus};

use crate::cli::worker::WorkerState;

pub struct IconHandlerAdapter<'a> {
    remote: &'a dyn UIRemote,
    worker_state: Arc<WorkerState>,
}

impl<'a> IconHandlerAdapter<'a> {
    pub fn new(remote: &'a dyn UIRemote, worker_state: Arc<WorkerState>) -> Self {
        Self {
            remote,
            worker_state,
        }
    }
}

impl IconHandler for IconHandlerAdapter<'_> {
    fn update_icon(&self, status: &IconStatus) -> anyhow::Result<()> {
        let (is_enabled, icon) = match status {
            IconStatus::Enabled => (true, TrayIcon::Normal),
            IconStatus::Disabled => (false, TrayIcon::Disabled),
            IconStatus::SecureInputDisabled => (true, TrayIcon::SystemDisabled),
        };

        self.worker_state.set_enabled(is_enabled);
        self.remote.update_tray_icon(icon);

        Ok(())
    }
}
