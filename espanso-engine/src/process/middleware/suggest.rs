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

use super::super::Middleware;
use super::match_exec::MatchResolver;
use super::suppress::EnabledStatusProvider;
use crate::event::{
    input::{Key, Status},
    internal::MatchesDetectedEvent,
    Event, EventType,
};

pub trait SuggestionHandler {
    /// The text that starts the suggestions, or `None` if they are disabled.
    fn prefix(&self) -> Option<&str>;
    /// The triggers that start with `query`.
    fn find(&self, query: &str) -> Vec<String>;
    /// Shows the triggers, so that the user can choose one. An empty list hides them.
    fn show(&self, triggers: &[String]);
}

#[derive(Default)]
struct State {
    /// Typed since the last separator, prefix included.
    typed: String,
    triggers: Vec<String>,
}

/// Suggests the matches whose trigger starts with what the user types after the prefix.
/// The chosen one is expanded in place of the typed text.
pub struct SuggestMiddleware<'a> {
    handler: &'a dyn SuggestionHandler,
    match_resolver: &'a dyn MatchResolver,
    enabled_status_provider: &'a dyn EnabledStatusProvider,
    state: RefCell<State>,
}

impl<'a> SuggestMiddleware<'a> {
    pub fn new(
        handler: &'a dyn SuggestionHandler,
        match_resolver: &'a dyn MatchResolver,
        enabled_status_provider: &'a dyn EnabledStatusProvider,
    ) -> Self {
        Self {
            handler,
            match_resolver,
            enabled_status_provider,
            state: RefCell::new(State::default()),
        }
    }
}

impl Middleware for SuggestMiddleware<'_> {
    fn name(&self) -> &'static str {
        "suggest"
    }

    fn next(&self, event: Event, _: &mut dyn FnMut(Event)) -> Event {
        let Some(prefix) = self.handler.prefix() else {
            return event;
        };
        let mut state = self.state.borrow_mut();

        if let EventType::SuggestionSelected(trigger) = &event.etype {
            // Delete the typed text, as if it was the trigger
            let typed = std::mem::take(&mut state.typed);
            self.update(&mut state, prefix);
            let mut matches = self.match_resolver.find_matches_from_trigger(trigger);
            for detected in &mut matches {
                detected.trigger = Some(typed.clone());
            }
            let is_search = false;
            let detected = MatchesDetectedEvent { matches, is_search };
            return Event::caused_by(event.source_id, EventType::MatchesDetected(detected));
        }

        let previous = state.typed.clone();
        update_typed(&mut state.typed, &event.etype);
        if !self.enabled_status_provider.is_config_enabled() {
            state.typed.clear();
        }
        if state.typed != previous {
            self.update(&mut state, prefix);
        }
        event
    }
}

impl SuggestMiddleware<'_> {
    fn update(&self, state: &mut State, prefix: &str) {
        let triggers = match state.typed.strip_prefix(prefix) {
            Some(query) if !query.is_empty() => self.handler.find(query),
            _ => Vec::new(),
        };
        if triggers.is_empty() && state.triggers.is_empty() {
            return;
        }
        state.triggers = triggers;
        self.handler.show(&state.triggers);
    }
}

fn update_typed(typed: &mut String, event_type: &EventType) {
    match event_type {
        EventType::Keyboard(event) if event.status == Status::Pressed => {
            match (&event.key, &event.value) {
                (
                    Key::Alt | Key::Shift | Key::CapsLock | Key::Meta | Key::NumLock | Key::Control,
                    _,
                ) => {}
                (Key::Backspace, _) => {
                    typed.pop();
                }
                (_, Some(value))
                    if !value.is_empty()
                        && !value.chars().any(|c| c.is_whitespace() || c.is_control()) =>
                {
                    typed.push_str(value);
                }
                _ => typed.clear(),
            }
        }
        // The cursor moved, or the text was expanded: it's no longer the one being typed.
        EventType::Mouse(_) | EventType::MatchesDetected(_) | EventType::HotKey(_) => typed.clear(),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::input::KeyboardEvent;
    use crate::event::internal::DetectedMatch;

    /// Records what it shows, and resolves each trigger to its length.
    struct Handler(RefCell<Vec<Vec<String>>>);

    impl SuggestionHandler for Handler {
        fn prefix(&self) -> Option<&str> {
            Some(">")
        }
        fn find(&self, query: &str) -> Vec<String> {
            ["gist", "giDiffTag", "date"]
                .iter()
                .filter(|t| t.starts_with(query))
                .map(|t| (*t).to_string())
                .collect()
        }
        fn show(&self, triggers: &[String]) {
            self.0.borrow_mut().push(triggers.to_vec());
        }
    }

    impl MatchResolver for Handler {
        fn find_matches_from_trigger(&self, trigger: &str) -> Vec<DetectedMatch> {
            let id = i32::try_from(trigger.len()).unwrap();
            vec![DetectedMatch {
                id,
                ..Default::default()
            }]
        }
    }

    impl EnabledStatusProvider for Handler {
        fn is_config_enabled(&self) -> bool {
            true
        }
    }

    fn key(key: Key, value: Option<&str>) -> Event {
        Event::caused_by(
            0,
            EventType::Keyboard(KeyboardEvent {
                key,
                value: value.map(String::from),
                status: Status::Pressed,
                variant: None,
            }),
        )
    }

    fn chars(middleware: &SuggestMiddleware, text: &str) {
        for c in text.chars() {
            middleware.next(key(Key::Other(0), Some(&c.to_string())), &mut |_| {});
        }
    }

    #[test]
    fn suggests_after_the_prefix_and_expands_the_selected_one() {
        let handler = Handler(RefCell::new(Vec::new()));
        let middleware = SuggestMiddleware::new(&handler, &handler, &handler);

        chars(&middleware, "gi");
        assert!(handler.0.borrow().is_empty());

        chars(&middleware, " >gi");
        let shown = handler.0.borrow().last().cloned().unwrap();
        assert_eq!(shown, vec!["gist".to_string(), "giDiffTag".to_string()]);

        let selected = Event::caused_by(0, EventType::SuggestionSelected("giDiffTag".into()));
        let event = middleware.next(selected, &mut |_| {});
        let EventType::MatchesDetected(detected) = event.etype else {
            panic!("expected an expansion");
        };
        assert_eq!(detected.matches[0].id, 9); // giDiffTag
        assert_eq!(detected.matches[0].trigger.as_deref(), Some(">gi"));
        assert_eq!(*handler.0.borrow().last().unwrap(), Vec::<String>::new());
    }
}
