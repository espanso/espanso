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

pub mod form;
pub mod manager;
pub mod search;
pub mod suggest;
pub mod textview;
pub mod tray;
pub mod troubleshoot;
pub mod welcome;
// Modulo runs its wizard inside the launcher, so it only needs some of the types
#[cfg_attr(feature = "modulo", allow(dead_code))]
pub mod wizard;

/// Version of the JSON protocol between espanso and the UI process, described in
/// docs/src/ch04-05-ui-protocol.md. Only increase it for breaking changes.
const PROTOCOL_VERSION: u32 = 1;
