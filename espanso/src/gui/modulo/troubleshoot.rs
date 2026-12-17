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

use std::path::{Path, PathBuf};

use anyhow::Error;
use espanso_config::error::{ErrorLevel, NonFatalErrorSet};
use serde::{Deserialize, Serialize};

use super::PROTOCOL_VERSION;

pub const TROUBLESHOOT_ARGS: &[&str] = &["troubleshoot", "-j", "-i", "-"];

/// What espanso sends to the troubleshoot window.
#[derive(Debug, Serialize, Deserialize)]
pub struct TroubleshootRequest {
    protocol_version: u32,
    pub is_fatal_error: bool,
    pub error_sets: Vec<TroubleshootErrorSet>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TroubleshootErrorSet {
    pub file: Option<PathBuf>,
    pub errors: Vec<TroubleshootError>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TroubleshootError {
    pub level: TroubleshootErrorLevel,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TroubleshootErrorLevel {
    Error,
    Warning,
}

/// What the troubleshoot window writes every time the user changes the
/// "don't show again" option.
#[derive(Debug, Serialize, Deserialize)]
pub struct TroubleshootAnswer {
    pub dont_show_again: bool,
}

impl TroubleshootRequest {
    pub fn non_fatal(error_sets: &[NonFatalErrorSet]) -> Self {
        let error_sets = error_sets
            .iter()
            .map(|error_set| TroubleshootErrorSet {
                file: Some(error_set.file.clone()),
                errors: error_set
                    .errors
                    .iter()
                    .map(|record| TroubleshootError {
                        level: match record.level {
                            ErrorLevel::Error => TroubleshootErrorLevel::Error,
                            ErrorLevel::Warning => TroubleshootErrorLevel::Warning,
                        },
                        message: format!("{:?}", record.error),
                    })
                    .collect(),
            })
            .collect();

        Self {
            protocol_version: PROTOCOL_VERSION,
            is_fatal_error: false,
            error_sets,
        }
    }

    pub fn fatal(error: &Error, config_dir: &Path) -> Self {
        let message = format!("{error:?}");
        let file = message
            .contains("missing default config")
            .then(|| config_dir.join("config").join("default.yml"));

        Self {
            protocol_version: PROTOCOL_VERSION,
            is_fatal_error: true,
            error_sets: vec![TroubleshootErrorSet {
                file,
                errors: vec![TroubleshootError {
                    level: TroubleshootErrorLevel::Error,
                    message,
                }],
            }],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::anyhow;
    use espanso_config::error::ErrorRecord;

    #[test]
    fn non_fatal_request_follows_the_documented_protocol() {
        let error_set = NonFatalErrorSet::new(
            Path::new("base.yml"),
            vec![
                ErrorRecord::error(anyhow!("bad match")),
                ErrorRecord::warn(anyhow!("odd match")),
            ],
        );

        let request = serde_json::to_value(TroubleshootRequest::non_fatal(&[error_set])).unwrap();
        assert_eq!(request["protocol_version"], 1);
        assert_eq!(request["is_fatal_error"], false);

        let error_set = &request["error_sets"][0];
        assert_eq!(error_set["file"], "base.yml");
        assert_eq!(error_set["errors"][0]["level"], "error");
        assert_eq!(error_set["errors"][1]["level"], "warning");
        // The message can include a backtrace, so only check how it starts
        let message = error_set["errors"][0]["message"].as_str().unwrap();
        assert!(message.starts_with("bad match"));
    }

    #[test]
    fn fatal_request_points_to_the_missing_default_config() {
        let dir = Path::new("espanso");

        let request = TroubleshootRequest::fatal(&anyhow!("missing default config"), dir);
        assert!(request.is_fatal_error);
        assert_eq!(
            request.error_sets[0].file,
            Some(dir.join("config").join("default.yml"))
        );

        let request = TroubleshootRequest::fatal(&anyhow!("another error"), dir);
        assert_eq!(request.error_sets[0].file, None);
    }
}
