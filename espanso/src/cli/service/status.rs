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

use std::path::Path;

use anyhow::{bail, Result};
use clap::ArgMatches;
use espanso_ipc::IPCClient;
use log::warn;
use serde::Serialize;

use crate::{
    error_eprintln,
    exit_code::{SERVICE_FAILURE, SERVICE_NOT_RUNNING, SERVICE_SUCCESS},
    gui::modulo::troubleshoot::{TroubleshootErrorSet, TroubleshootRequest},
    info_println,
    ipc::{create_ipc_client_to_worker, IPCEvent, WorkerStatusPayload},
    lock::{acquire_daemon_lock, acquire_worker_lock},
    path::Paths,
    VERSION,
};

/// Version of the `espanso status --json` output format, described in
/// docs/src/ch04-05-ui-protocol.md. Only increase it for breaking changes.
const STATUS_PROTOCOL_VERSION: u32 = 1;

#[derive(Debug, Serialize)]
pub struct StatusOutput {
    pub protocol_version: u32,
    pub daemon_running: bool,
    pub worker_running: bool,
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secure_input: Option<bool>,
    pub version: String,
    pub is_fatal_error: bool,
    pub config_errors: Vec<TroubleshootErrorSet>,
}

pub fn status_main(paths: &Paths, args: &ArgMatches) -> i32 {
    if args.is_present("json") {
        return status_json(paths);
    }

    let lock_file = acquire_worker_lock(&paths.runtime);
    if lock_file.is_some() {
        error_eprintln!("espanso is not running");
        return SERVICE_NOT_RUNNING;
    }
    drop(lock_file);

    info_println!("espanso is running");
    SERVICE_SUCCESS
}

fn status_json(paths: &Paths) -> i32 {
    let status = collect_status(paths);
    match serde_json::to_string_pretty(&status) {
        Ok(json) => {
            println!("{json}");
            status_exit_code(&status)
        }
        Err(err) => {
            error_eprintln!("unable to serialize status output: {err}");
            SERVICE_FAILURE
        }
    }
}

fn status_exit_code(status: &StatusOutput) -> i32 {
    if status.daemon_running && status.worker_running {
        SERVICE_SUCCESS
    } else {
        SERVICE_NOT_RUNNING
    }
}

fn collect_status(paths: &Paths) -> StatusOutput {
    let daemon_running = acquire_daemon_lock(&paths.runtime).is_none();
    let worker_running = acquire_worker_lock(&paths.runtime).is_none();

    let (enabled, secure_input) = if worker_running {
        match query_worker_status(&paths.runtime) {
            Ok(worker_status) => (Some(worker_status.enabled), worker_status.secure_input),
            Err(err) => {
                warn!("unable to query worker status via IPC: {err}");
                (None, None)
            }
        }
    } else {
        (None, None)
    };

    let troubleshoot = match crate::config::load_config(&paths.config) {
        Ok(result) => TroubleshootRequest::non_fatal(&result.non_fatal_errors),
        Err(err) => TroubleshootRequest::fatal(&err, &paths.config),
    };

    StatusOutput {
        protocol_version: STATUS_PROTOCOL_VERSION,
        daemon_running,
        worker_running,
        enabled,
        secure_input,
        version: VERSION.to_string(),
        is_fatal_error: troubleshoot.is_fatal_error,
        config_errors: troubleshoot.error_sets,
    }
}

fn query_worker_status(runtime_dir: &Path) -> Result<WorkerStatusPayload> {
    let mut client = create_ipc_client_to_worker(runtime_dir)?;
    match client.send_sync(IPCEvent::StatusRequest)? {
        IPCEvent::StatusResponse(payload) => Ok(payload),
        other => bail!("unexpected IPC response: {:?}", other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::create_worker_ipc_server;
    use espanso_ipc::{EventHandlerResponse, IPCServer};
    use tempdir::TempDir;

    fn test_env(prefix: &str) -> (TempDir, Paths) {
        #[cfg(unix)]
        let dir = TempDir::new_in("/tmp", prefix).unwrap();
        #[cfg(not(unix))]
        let dir = TempDir::new(prefix).unwrap();

        let paths = Paths {
            config: dir.path().join("c"),
            runtime: dir.path().join("r"),
            packages: dir.path().join("p"),
            is_portable_mode: false,
        };
        for p in [&paths.config, &paths.runtime, &paths.packages] {
            std::fs::create_dir_all(p).unwrap();
        }
        crate::config::populate_default_config(&paths.config).unwrap();
        (dir, paths)
    }

    #[test]
    fn status_output_follows_documented_json_shape() {
        let mut status = StatusOutput {
            protocol_version: STATUS_PROTOCOL_VERSION,
            daemon_running: true,
            worker_running: true,
            enabled: Some(true),
            secure_input: None,
            version: VERSION.to_string(),
            is_fatal_error: false,
            config_errors: Vec::new(),
        };
        let value = serde_json::to_value(&status).unwrap();
        assert_eq!(
            value,
            serde_json::json!({
                "protocol_version": 1,
                "daemon_running": true,
                "worker_running": true,
                "enabled": true,
                "version": VERSION,
                "is_fatal_error": false,
                "config_errors": [],
            })
        );
        assert_eq!(status_exit_code(&status), SERVICE_SUCCESS);

        status.secure_input = Some(true);
        assert_eq!(serde_json::to_value(&status).unwrap()["secure_input"], true);

        status.worker_running = false;
        status.enabled = None;
        status.secure_input = None;
        let stopped = serde_json::to_value(&status).unwrap();
        assert_eq!(stopped.get("enabled"), Some(&serde_json::Value::Null));
        assert_eq!(status_exit_code(&status), SERVICE_NOT_RUNNING);
    }

    #[test]
    fn collect_status_reports_valid_non_fatal_and_fatal_configs() {
        let (_dir, paths) = test_env("escfg");

        let status = collect_status(&paths);
        assert!(!status.daemon_running && !status.worker_running);
        assert_eq!(status.enabled, None);
        assert!(!status.is_fatal_error && status.config_errors.is_empty());
        assert_eq!(status_exit_code(&status), SERVICE_NOT_RUNNING);

        // Non-fatal match error
        let base_match = paths.config.join("match").join("base.yml");
        std::fs::write(&base_match, "matches:\n  - trigger: [broken\n").unwrap();
        let status = collect_status(&paths);
        assert!(!status.is_fatal_error && status.config_errors.len() == 1);
        assert_eq!(
            std::fs::canonicalize(status.config_errors[0].file.as_ref().unwrap()).unwrap(),
            std::fs::canonicalize(&base_match).unwrap()
        );

        // Fatal error (missing default.yml)
        let default_cfg = paths.config.join("config").join("default.yml");
        std::fs::remove_file(&default_cfg).unwrap();
        let status = collect_status(&paths);
        assert!(status.is_fatal_error && status.config_errors.len() == 1);
        assert_eq!(status.config_errors[0].file, Some(default_cfg));
    }

    #[test]
    fn collect_status_checks_locks_and_queries_worker_ipc() {
        let (_dir, paths) = test_env("esipc");

        // Daemon running, worker not running
        let daemon_lock = acquire_daemon_lock(&paths.runtime).unwrap();
        let status = collect_status(&paths);
        assert!(status.daemon_running && !status.worker_running);
        assert_eq!(status.enabled, None);
        assert_eq!(status_exit_code(&status), SERVICE_NOT_RUNNING);

        // Both daemon and worker running with mock IPC server
        let worker_lock = acquire_worker_lock(&paths.runtime).unwrap();
        let server = create_worker_ipc_server(&paths.runtime).unwrap();
        let server_handle = std::thread::spawn(move || {
            server
                .run(Box::new(|event| match event {
                    IPCEvent::StatusRequest => EventHandlerResponse::Response(
                        IPCEvent::StatusResponse(WorkerStatusPayload {
                            enabled: false,
                            secure_input: Some(true),
                        }),
                    ),
                    IPCEvent::Exit => EventHandlerResponse::Exit,
                    _ => EventHandlerResponse::NoResponse,
                }))
                .unwrap();
        });

        let status = collect_status(&paths);
        assert!(status.daemon_running && status.worker_running);
        assert_eq!(status.enabled, Some(false));
        assert_eq!(status.secure_input, Some(true));
        assert_eq!(status_exit_code(&status), SERVICE_SUCCESS);

        create_ipc_client_to_worker(&paths.runtime)
            .unwrap()
            .send_async(IPCEvent::Exit)
            .unwrap();
        server_handle.join().unwrap();
        drop((worker_lock, daemon_lock));
    }
}
