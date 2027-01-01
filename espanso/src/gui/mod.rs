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

use std::{collections::HashMap, path::Path};

use anyhow::Result;
use serde::Serialize;

pub mod modulo;

pub trait SearchUI {
    fn show(&self, items: &[SearchItem], hint: Option<&str>) -> Result<Option<String>>;
}

#[derive(Debug)]
pub struct SearchItem {
    pub id: String,
    pub label: String,
    pub tag: Option<String>,
    pub additional_search_terms: Vec<String>,
    pub is_builtin: bool,
    pub details: Option<MatchDetails>,
}

/// Optional information about a user match, for UIs that show more than its label.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MatchDetails {
    pub kind: MatchKind,
    pub is_regex: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MatchKind {
    Text,
    Markdown,
    Html,
    Image,
    Form,
}

pub trait FormUI {
    fn show(
        &self,
        layout: &str,
        fields: &HashMap<String, FormField>,
    ) -> Result<Option<HashMap<String, String>>>;
}

/// A choice/list option. `label` is the text shown to the user;
/// `id` is the value actually output when selected.
#[derive(Debug, Clone)]
pub struct ChoiceItem {
    pub id: String,
    pub label: String,
}

impl From<String> for ChoiceItem {
    fn from(s: String) -> Self {
        Self { id: s.clone(), label: s }
    }
}

#[derive(Debug)]
pub enum FormField {
    Text {
        default: Option<String>,
        multiline: bool,
    },
    Choice {
        default: Option<String>,
        values: Vec<ChoiceItem>,
    },
    List {
        default: Option<String>,
        values: Vec<ChoiceItem>,
        separator: String,
    },
}

pub trait TextUI {
    fn show_text(&self, title: &str, text: &str) -> Result<()>;
    fn show_file(&self, title: &str, path: &Path) -> Result<()>;
}
