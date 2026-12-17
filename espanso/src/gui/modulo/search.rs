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

use serde::Serialize;
use serde_json::Value;
use std::{collections::HashMap, convert::TryInto};

use crate::gui::{MatchDetails, SearchItem, SearchUI};

use super::{manager::ModuloManager, PROTOCOL_VERSION};

pub trait ModuloSearchUIOptionProvider {
    fn get_post_search_delay(&self) -> usize;
}

pub struct ModuloSearchUI<'a> {
    manager: &'a ModuloManager,
    option_provider: &'a dyn ModuloSearchUIOptionProvider,
}

impl<'a> ModuloSearchUI<'a> {
    pub fn new(
        manager: &'a ModuloManager,
        option_provider: &'a dyn ModuloSearchUIOptionProvider,
    ) -> Self {
        Self {
            manager,
            option_provider,
        }
    }
}

impl SearchUI for ModuloSearchUI<'_> {
    fn show(&self, items: &[SearchItem], hint: Option<&str>) -> anyhow::Result<Option<String>> {
        let modulo_config = ModuloSearchConfig {
            protocol_version: PROTOCOL_VERSION,
            title: "espanso",
            hint,
            items: convert_items(items),
        };

        let json_config = serde_json::to_string(&modulo_config)?;
        let output = self
            .manager
            .invoke(&["search", "-j", "-i", "-"], &json_config)?;
        let json: Result<HashMap<String, Value>, _> = serde_json::from_str(&output);
        let result = match json {
            Ok(json) => {
                if let Some(Value::String(selected_id)) = json.get("selected") {
                    Ok(Some(selected_id.clone()))
                } else {
                    Ok(None)
                }
            }
            Err(error) => Err(error.into()),
        };

        let post_search_delay = self.option_provider.get_post_search_delay();
        if post_search_delay > 0 {
            std::thread::sleep(std::time::Duration::from_millis(
                post_search_delay.try_into().unwrap(),
            ));
        }

        result
    }
}

#[derive(Debug, Serialize)]
struct ModuloSearchConfig<'a> {
    protocol_version: u32,
    title: &'a str,
    hint: Option<&'a str>,
    items: Vec<ModuloSearchItemConfig<'a>>,
}

#[derive(Debug, Serialize)]
struct ModuloSearchItemConfig<'a> {
    id: &'a str,
    label: &'a str,
    trigger: Option<&'a str>,
    search_terms: Vec<&'a str>,
    is_builtin: bool,
    #[serde(flatten)]
    details: Option<&'a MatchDetails>,
}

fn convert_items(items: &'_ [SearchItem]) -> Vec<ModuloSearchItemConfig<'_>> {
    items
        .iter()
        .map(|item| ModuloSearchItemConfig {
            id: &item.id,
            label: &item.label,
            trigger: item.tag.as_deref(),
            search_terms: if item.additional_search_terms.is_empty() {
                vec![]
            } else {
                item.additional_search_terms
                    .iter()
                    .map(String::as_str)
                    .collect()
            },
            is_builtin: item.is_builtin,
            details: item.details.as_ref(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::MatchKind;
    use serde_json::json;

    fn payload() -> String {
        let items = [
            SearchItem {
                id: "1".to_string(),
                label: "Greeting".to_string(),
                tag: Some(":hi".to_string()),
                additional_search_terms: vec![":hi".to_string()],
                is_builtin: false,
                details: Some(MatchDetails {
                    kind: MatchKind::Markdown,
                    is_regex: false,
                    preview: Some("**Hello**".to_string()),
                    source: None,
                }),
            },
            SearchItem {
                id: "2".to_string(),
                label: "Choice".to_string(),
                tag: None,
                additional_search_terms: vec![],
                is_builtin: false,
                details: None,
            },
        ];

        serde_json::to_string(&ModuloSearchConfig {
            protocol_version: PROTOCOL_VERSION,
            title: "espanso",
            hint: None,
            items: convert_items(&items),
        })
        .unwrap()
    }

    #[test]
    fn search_payload_follows_the_documented_protocol() {
        assert_eq!(
            serde_json::from_str::<Value>(&payload()).unwrap(),
            json!({
                "protocol_version": 1,
                "title": "espanso",
                "hint": null,
                "items": [
                    {
                        "id": "1",
                        "label": "Greeting",
                        "trigger": ":hi",
                        "search_terms": [":hi"],
                        "is_builtin": false,
                        "kind": "markdown",
                        "is_regex": false,
                        "preview": "**Hello**"
                    },
                    {
                        "id": "2",
                        "label": "Choice",
                        "trigger": null,
                        "search_terms": [],
                        "is_builtin": false
                    }
                ]
            })
        );
    }

    #[cfg(feature = "modulo")]
    #[test]
    fn modulo_accepts_the_search_payload() {
        let config: espanso_modulo::search::config::SearchConfig =
            serde_json::from_str(&payload()).unwrap();
        assert_eq!(config.items.len(), 2);
    }
}
