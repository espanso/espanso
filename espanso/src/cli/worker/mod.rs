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

#[cfg(target_os = "macos")]
use std::sync::Mutex;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use crossbeam::channel::unbounded;
use espanso_engine::event::ExitMode;
use log::{debug, error, info};

use crate::{
    cli::util::prevent_running_as_root_on_macos,
    exit_code::{
        WORKER_ALREADY_RUNNING, WORKER_EXIT_ALL_PROCESSES, WORKER_GENERAL_ERROR, WORKER_RESTART,
        WORKER_SUCCESS,
    },
    lock::acquire_worker_lock,
};

use self::ui::util::{convert_icon_paths_to_tray_vec, convert_light_icon_paths_to_tray_vec};

use super::{CliModule, CliModuleArgs};

mod builtin;
mod config;
mod context;
mod daemon_monitor;
mod engine;
mod ipc;
mod match_cache;
mod secure_input;
mod stats_recorder;
mod ui;

#[derive(Debug)]
pub struct WorkerState {
    enabled: AtomicBool,
    #[cfg(target_os = "macos")]
    secure_input: AtomicBool,
    /// Name of the application currently holding `SecureInput`, or `None`. Only meaningful
    /// together with `secure_input`: kept separately because an app name doesn't fit in an
    /// `AtomicBool`.
    #[cfg(target_os = "macos")]
    secure_input_app: Mutex<Option<String>>,
}

impl WorkerState {
    pub fn new() -> Self {
        Self {
            enabled: AtomicBool::new(true),
            #[cfg(target_os = "macos")]
            secure_input: AtomicBool::new(false),
            #[cfg(target_os = "macos")]
            secure_input_app: Mutex::new(None),
        }
    }
    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
    }
    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Release);
    }
    #[cfg(target_os = "macos")]
    pub fn secure_input(&self) -> Option<bool> {
        Some(self.secure_input.load(Ordering::Acquire))
    }
    #[cfg(not(target_os = "macos"))]
    pub fn secure_input(&self) -> Option<bool> {
        None
    }
    #[cfg(target_os = "macos")]
    pub fn secure_input_app(&self) -> Option<String> {
        self.secure_input_app
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
    #[cfg(not(target_os = "macos"))]
    pub fn secure_input_app(&self) -> Option<String> {
        None
    }
    #[cfg(target_os = "macos")]
    pub fn set_secure_input(&self, active: bool, app_name: Option<String>) {
        self.secure_input.store(active, Ordering::Release);
        *self
            .secure_input_app
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = app_name;
    }
}

pub fn new() -> CliModule {
    #[allow(clippy::needless_update)]
    CliModule {
        requires_paths: true,
        requires_config: true,
        requires_linux_capabilities: true,
        enable_logs: true,
        log_mode: super::LogMode::AppendOnly,
        subcommand: "worker".to_string(),
        entry: worker_main,
        ..Default::default()
    }
}

fn worker_main(args: CliModuleArgs) -> i32 {
    prevent_running_as_root_on_macos();

    let paths = args.paths.expect("missing paths in worker main");
    let cli_args = args.cli_args.expect("missing cli_args in worker main");

    // When restarted, the daemon passes the reason why the worker was restarted (config_change, etc)
    let start_reason = cli_args.value_of("start-reason").map(String::from);
    debug!("starting with start-reason = {start_reason:?}");

    // Avoid running multiple worker instances
    let lock_file = acquire_worker_lock(&paths.runtime);
    if lock_file.is_none() {
        error!("worker is already running!");
        return WORKER_ALREADY_RUNNING;
    }

    let config_store = args
        .config_store
        .expect("missing config store in worker main");
    let match_store = args
        .match_store
        .expect("missing match store in worker main");

    // TODO: show config loading errors in a GUI, if any

    let use_evdev_backend = if cfg!(feature = "wayland") {
        true
    } else {
        std::env::var("USE_EVDEV").unwrap_or_else(|_| "false".to_string()) == "true"
    };

    let icon_paths =
        crate::icon::load_icon_paths(&paths.runtime).expect("unable to initialize icons");

    // Initialize stats database and set recorder (configurable, default OFF)
    if config_store.default().stats_enabled() {
        if let Err(err) = crate::cli::stats::init_stats_db_in(&paths.config) {
            error!("failed to initialize stats database: {}", err);
        } else {
            espanso_engine::process::set_global_recorder(Box::new(
                stats_recorder::DefaultStatsRecorder,
            ));
            info!("stats recorder initialized");
        }
    } else {
        info!("stats recorder disabled by config");
    }

    let (remote, mut eventloop) = espanso_ui::create_ui(espanso_ui::UIOptions {
        show_icon: config_store.default().show_icon(),
        icon_paths: convert_icon_paths_to_tray_vec(&icon_paths),
        light_icon_paths: convert_light_icon_paths_to_tray_vec(&icon_paths),
        notification_icon_path: icon_paths
            .logo
            .as_ref()
            .map(|path| path.to_string_lossy().to_string()),
    })
    .expect("unable to create tray icon UI module");

    eventloop
        .initialize()
        .expect("unable to initialize UI module");

    let (engine_exit_notify, engine_exit_receiver) = unbounded();
    let (ipc_event_notify, ipc_event_receiver) = unbounded();
    let (engine_ui_event_sender, engine_ui_event_receiver) = unbounded();
    let (engine_secure_input_sender, engine_secure_input_receiver) = unbounded();
    let worker_state = Arc::new(WorkerState::new());

    // Initialize the engine on another thread and start it
    let engine_handle = engine::initialize_and_spawn(
        paths.clone(),
        config_store,
        match_store,
        remote,
        engine_exit_receiver,
        engine_ui_event_receiver,
        engine_ui_event_sender.clone(),
        engine_secure_input_receiver,
        use_evdev_backend,
        start_reason,
        ipc_event_receiver,
        ipc_event_notify.clone(),
        Arc::clone(&worker_state),
    )
    .expect("unable to initialize engine");

    // Setup the IPC server
    ipc::initialize_and_spawn(
        &paths.runtime,
        engine_exit_notify.clone(),
        ipc_event_notify,
        Arc::clone(&worker_state),
    )
    .expect("unable to initialize IPC server");

    // If specified, automatically monitor the daemon status and
    // terminate the worker if the daemon terminates
    // This is needed to avoid "dangling" worker processes
    // if the daemon crashes or is forcefully terminated.
    if cli_args.is_present("monitor-daemon") {
        daemon_monitor::initialize_and_spawn(&paths.runtime, engine_exit_notify)
            .expect("unable to initialize daemon monitor thread");
    }

    secure_input::initialize_and_spawn(engine_secure_input_sender, worker_state)
        .expect("unable to initialize secure input watcher");

    eventloop
        .run(Box::new(move |event| {
            if let Err(error) = engine_ui_event_sender.send(event) {
                error!("unable to send UIEvent to engine: {error}");
                panic!("broken UI->Engine channel");
            }
        }))
        .expect("unable to run main eventloop");

    info!("waiting for engine exit mode...");
    match engine_handle.join() {
        Ok(mode) => match mode {
            ExitMode::Exit => {
                info!("exiting worker process...");
                WORKER_SUCCESS
            }
            ExitMode::ExitAllProcesses => {
                info!("exiting worker process and daemon...");
                WORKER_EXIT_ALL_PROCESSES
            }
            ExitMode::RestartWorker => {
                info!("exiting worker (to be restarted)");
                WORKER_RESTART
            }
        },
        Err(err) => {
            error!("unable to read engine exit mode: {err:?}");
            WORKER_GENERAL_ERROR
        }
    }
}
