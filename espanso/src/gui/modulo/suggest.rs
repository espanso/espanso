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

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::ops::Bound;
use std::process::{ChildStdin, Stdio};

use anyhow::{Context, Result};
use crossbeam::channel::Sender;
use espanso_config::matches::{Match, MatchCause};
use espanso_engine::{event::EventType, process::SuggestionHandler};
use log::error;
use serde::{Deserialize, Serialize};

use super::{manager::ModuloManager, PROTOCOL_VERSION};

const SUGGEST_ARGS: &[&str] = &["suggest", "-j", "-i", "-"];
const MAX_SUGGESTIONS: usize = 10;

#[derive(Debug, Serialize)]
struct SuggestRequest<'a> {
    protocol_version: u32,
    items: Vec<SuggestItem<'a>>,
}

/// What the UI writes, one per line, when the user chooses a suggestion.
#[derive(Debug, Deserialize)]
struct SuggestAnswer {
    selected: String,
}

#[derive(Debug, Serialize)]
struct SuggestItem<'a> {
    trigger: &'a str,
    label: &'a str,
}

/// Sends the suggestions to a UI process, started the first time there is something to show.
/// The choices of the user are sent to the engine through `events`.
pub struct ModuloSuggestUI {
    prefix: Option<String>,
    triggers: BTreeMap<String, String>,
    stdin: RefCell<Option<ChildStdin>>,
    events: Sender<EventType>,
}

impl ModuloSuggestUI {
    pub fn new<'a>(
        prefix: Option<String>,
        matches: impl Iterator<Item = &'a Match>,
        events: Sender<EventType>,
    ) -> Self {
        let mut triggers = BTreeMap::new();
        if prefix.is_some() {
            for m in matches {
                if let MatchCause::Trigger(cause) = &m.cause {
                    let label = m.description().lines().next().unwrap_or_default();
                    for trigger in &cause.triggers {
                        triggers.insert(trigger.clone(), label.to_string());
                    }
                }
            }
        }

        Self {
            prefix,
            triggers,
            stdin: RefCell::new(None),
            events,
        }
    }

    fn send(&self, line: &str) -> Result<()> {
        let mut stdin = self.stdin.borrow_mut();
        // A second try starts a new UI, if the previous one exited
        for _ in 0..2 {
            if stdin.is_none() {
                *stdin = Some(spawn(self.events.clone())?);
            }
            let pipe = stdin.as_mut().context("missing stdin")?;
            if writeln!(pipe, "{line}").and_then(|()| pipe.flush()).is_ok() {
                return Ok(());
            }
            *stdin = None;
        }
        anyhow::bail!("the suggestion UI doesn't accept the request")
    }
}

impl SuggestionHandler for ModuloSuggestUI {
    fn prefix(&self) -> Option<&str> {
        self.prefix.as_deref()
    }

    fn find(&self, query: &str) -> Vec<String> {
        self.triggers
            .range::<str, _>((Bound::Included(query), Bound::Unbounded))
            .map(|(trigger, _)| trigger)
            .take_while(|trigger| trigger.starts_with(query))
            .take(MAX_SUGGESTIONS)
            .cloned()
            .collect()
    }

    fn show(&self, triggers: &[String]) {
        let items = triggers
            .iter()
            .map(|trigger| SuggestItem {
                trigger,
                label: self.triggers.get(trigger).map_or("", String::as_str),
            })
            .collect();
        let request = SuggestRequest {
            protocol_version: PROTOCOL_VERSION,
            items,
        };
        let result = serde_json::to_string(&request)
            .map_err(anyhow::Error::from)
            .and_then(|line| self.send(&line));
        if let Err(err) = result {
            error!("unable to show the suggestions: {err:?}");
        }
    }
}

fn spawn(events: Sender<EventType>) -> Result<ChildStdin> {
    let mut command = ModuloManager::ui_command(SUGGEST_ARGS)?;
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::util::set_command_flags(&mut command);

    let mut child = command.spawn()?;
    let stdin = child.stdin.take().context("missing stdin")?;
    let stdout = child.stdout.take().context("missing stdout")?;
    let stderr = child.stderr.take().context("missing stderr")?;
    std::thread::Builder::new()
        .name("suggest-answers".to_string())
        .spawn(move || {
            let lines = BufReader::new(stdout).lines().map_while(Result::ok);
            for answer in lines.filter_map(|line| serde_json::from_str::<SuggestAnswer>(&line).ok())
            {
                let _ = events.send(EventType::SuggestionSelected(answer.selected));
            }
        })?;
    std::thread::Builder::new()
        .name("suggest-errors".to_string())
        .spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                error!("suggestion UI reported an error: {line}");
            }
            let _ = child.wait();
        })?;
    Ok(stdin)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_triggers_that_start_with_the_query() {
        let ui = ModuloSuggestUI {
            prefix: Some(">".to_string()),
            triggers: [":sig", ":signature", ":date", ":s"]
                .iter()
                .map(|t| ((*t).to_string(), String::new()))
                .collect(),
            stdin: RefCell::new(None),
            events: crossbeam::channel::unbounded().0,
        };

        assert_eq!(ui.find(":si"), vec![":sig", ":signature"]);
        assert_eq!(ui.find(":signature"), vec![":signature"]);
        assert_eq!(ui.find(":x"), Vec::<String>::new());
    }
}
