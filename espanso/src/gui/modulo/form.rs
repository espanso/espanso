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
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::convert::TryInto;

use crate::gui::{FormField, FormUI};

use super::{manager::ModuloManager, PROTOCOL_VERSION};

pub trait ModuloFormUIOptionProvider {
    fn get_post_form_delay(&self) -> usize;
    fn get_max_form_width(&self) -> usize;
    fn get_max_form_height(&self) -> usize;
}

pub struct ModuloFormUI<'a> {
    manager: &'a ModuloManager,
    option_provider: &'a dyn ModuloFormUIOptionProvider,
}

impl<'a> ModuloFormUI<'a> {
    pub fn new(
        manager: &'a ModuloManager,
        option_provider: &'a dyn ModuloFormUIOptionProvider,
    ) -> Self {
        Self {
            manager,
            option_provider,
        }
    }
}

impl FormUI for ModuloFormUI<'_> {
    fn show(
        &self,
        layout: &str,
        fields: &HashMap<String, FormField>,
    ) -> anyhow::Result<Option<HashMap<String, String>>> {
        let modulo_form_config = ModuloFormConfig {
            protocol_version: PROTOCOL_VERSION,
            title: "espanso",
            layout,
            fields: convert_fields_into_object(fields),
            max_form_width: self.option_provider.get_max_form_width(),
            max_form_height: self.option_provider.get_max_form_height(),
        };

        let json_config = serde_json::to_string(&modulo_form_config)?;
        let output = self
            .manager
            .invoke(&["form", "-j", "-i", "-"], &json_config)?;
        let json: Result<HashMap<String, String>, _> = serde_json::from_str(&output);
        let result = match json {
            Ok(json) => {
                if json.is_empty() {
                    Ok(None)
                } else {
                    Ok(Some(json))
                }
            }
            Err(error) => Err(error.into()),
        };

        let post_form_delay = self.option_provider.get_post_form_delay();
        if post_form_delay > 0 {
            std::thread::sleep(std::time::Duration::from_millis(
                post_form_delay.try_into().unwrap(),
            ));
        }

        result
    }
}

#[derive(Debug, Serialize)]
struct ModuloFormConfig<'a> {
    protocol_version: u32,
    title: &'a str,
    layout: &'a str,
    fields: Map<String, Value>,
    max_form_width: usize,
    max_form_height: usize,
}

fn choice_items_to_json(values: &[crate::gui::ChoiceItem]) -> Vec<Value> {
    values
        .iter()
        .map(|item| {
            if item.id == item.label {
                json!(item.label)
            } else {
                json!({"id": item.id, "label": item.label})
            }
        })
        .collect()
}

fn convert_fields_into_object(fields: &HashMap<String, FormField>) -> Map<String, Value> {
    let mut obj = Map::new();
    for (name, field) in fields {
        let value = match field {
            FormField::Text { default, multiline } => json!({
              "type": "text",
              "default": default,
              "multiline": multiline,
            }),
            FormField::Choice { default, values } => {
                json!({
                  "type": "choice",
                  "default": default,
                  "values": choice_items_to_json(values),
                })
            }
            FormField::List {
                default,
                values,
                separator,
            } => {
                json!({
                  "type": "list",
                  "default": default,
                  "values": choice_items_to_json(values),
                  "separator": separator,
                })
            }
        };
        obj.insert(name.clone(), value);
    }
    obj
}

#[cfg(test)]
mod tests {
    use super::*;

    fn payload() -> String {
        let fields = HashMap::from([(
            "name".to_string(),
            FormField::Text {
                default: None,
                multiline: true,
            },
        )]);

        serde_json::to_string(&ModuloFormConfig {
            protocol_version: PROTOCOL_VERSION,
            title: "espanso",
            layout: "Hello [[name]]",
            fields: convert_fields_into_object(&fields),
            max_form_width: 700,
            max_form_height: 500,
        })
        .unwrap()
    }

    #[test]
    fn form_payload_follows_the_documented_protocol() {
        assert_eq!(
            serde_json::from_str::<Value>(&payload()).unwrap(),
            json!({
                "protocol_version": 1,
                "title": "espanso",
                "layout": "Hello [[name]]",
                "fields": {
                    "name": { "type": "text", "default": null, "multiline": true }
                },
                "max_form_width": 700,
                "max_form_height": 500
            })
        );
    }

    #[cfg(feature = "modulo")]
    #[test]
    fn modulo_accepts_the_form_payload() {
        let config: espanso_modulo::form::config::FormConfig =
            serde_json::from_str(&payload()).unwrap();
        assert!(config.fields.contains_key("name"));
    }
}
