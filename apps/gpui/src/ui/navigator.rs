//! The keys of every list that drops from a control, as Base UI's menus and comboboxes have them:
//! the arrows move one highlight that wraps round and skips what is off, Home and End go to the
//! ends, letters typed find a row, Enter picks, Esc closes, and → and ← go into and out of a
//! submenu or the next column. It holds no rows, only which one is lit, so a view drives it with
//! its rows each time. `fixtures/navigator.json` holds it to what the Swift and Kotlin ones do.

use std::time::{Duration, Instant};

/// How long typed letters keep adding up to one search.
const TYPING_PAUSE: Duration = Duration::from_millis(500);

/// A row as the keys see it: the words typing finds it by, and whether it can be picked.
#[derive(Clone, Copy)]
pub struct NavItem<'a> {
    pub label: &'a str,
    pub enabled: bool,
}

impl<'a> NavItem<'a> {
    pub fn new(label: &'a str) -> Self {
        Self { label, enabled: true }
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

/// Rows that can all be picked, by their words.
pub fn nav_items(labels: &[impl AsRef<str>]) -> Vec<NavItem<'_>> {
    labels.iter().map(|label| NavItem::new(label.as_ref())).collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NavKey {
    Up,
    Down,
    Home,
    End,
    Enter,
    Space,
    Escape,
    Tab,
    Left,
    Right,
    Char(String),
}

impl NavKey {
    /// The key of a GPUI keystroke, without the ones held with ⌘ or ⌃, which are shortcuts.
    pub fn from_keystroke(keystroke: &gpui_kit::Keystroke) -> Option<Self> {
        let modifiers = keystroke.modifiers;
        if modifiers.platform || modifiers.control || modifiers.alt {
            return None;
        }
        Some(match keystroke.key.as_str() {
            "up" => Self::Up,
            "down" => Self::Down,
            "home" | "pageup" => Self::Home,
            "end" | "pagedown" => Self::End,
            "enter" => Self::Enter,
            "space" => Self::Space,
            "escape" => Self::Escape,
            "tab" => Self::Tab,
            "left" => Self::Left,
            "right" => Self::Right,
            _ => {
                let typed = keystroke.key_char.clone()?;
                if typed.trim().is_empty() {
                    return None;
                }
                Self::Char(typed)
            }
        })
    }
}

/// Who has the keys: the list itself, which finds rows by the letters typed, or a search field
/// over it, which types them and gives the list only the arrows, Enter and Esc. → and ← leave the
/// field only from the end and the start of what it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavMode {
    Menu,
    Search { at_start: bool, at_end: bool, empty: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavOutcome {
    /// The highlight moved by the keys, to be scrolled into sight.
    Moved,
    /// The row was picked. Whether the list closes is the view's to say: a check stays open.
    Activate(usize),
    Close,
    /// → on the row: into its submenu, or on to the next column.
    Into,
    /// ←: out of the submenu, or back to the column before.
    Out,
    Ignored,
}

#[derive(Default, Clone, Debug)]
pub struct Navigator {
    highlighted: Option<usize>,
    typed: String,
    typed_at: Option<Instant>,
    typed_from: Option<usize>,
}

impl Navigator {
    pub fn highlighted(&self) -> Option<usize> {
        self.highlighted
    }

    pub fn is_highlighted(&self, index: usize) -> bool {
        self.highlighted == Some(index)
    }

    /// Starts on the row that is chosen, or the first when the keys opened it, or none, as a click
    /// opens a menu with nothing lit until the first arrow.
    pub fn open(&mut self, items: &[NavItem], chosen: Option<usize>, from_keys: bool) {
        *self = Self::default();
        let chosen = chosen.filter(|&index| items.get(index).is_some_and(|item| item.enabled));
        self.highlighted = chosen.or_else(|| from_keys.then(|| first(items)).flatten());
    }

    pub fn set(&mut self, index: Option<usize>) {
        self.highlighted = index;
        self.typed.clear();
        self.typed_at = None;
    }

    /// Lights the first row, as a search does with what it finds.
    pub fn highlight_first(&mut self, items: &[NavItem]) {
        self.set(first(items));
    }

    /// Lets go of a row that is gone or off now that the rows changed.
    pub fn fit(&mut self, items: &[NavItem]) {
        if self.highlighted.is_some_and(|index| !items.get(index).is_some_and(|item| item.enabled)) {
            self.highlighted = None;
        }
    }

    /// The pointer lights the row it is over, which the keys go on from.
    pub fn hover(&mut self, index: usize, items: &[NavItem]) {
        if items.get(index).is_some_and(|item| item.enabled) {
            self.highlighted = Some(index);
        }
    }

    /// The pointer left the row: nothing is lit, as in Base UI's menus.
    pub fn leave(&mut self, index: usize) {
        if self.highlighted == Some(index) {
            self.highlighted = None;
        }
    }

    pub fn key(&mut self, key: &NavKey, items: &[NavItem], mode: NavMode) -> NavOutcome {
        self.key_at(key, items, mode, Instant::now())
    }

    fn key_at(&mut self, key: &NavKey, items: &[NavItem], mode: NavMode, now: Instant) -> NavOutcome {
        let searching = matches!(mode, NavMode::Search { .. });
        let typing = !self.typed.is_empty() && self.typed_at.is_some_and(|at| now - at <= TYPING_PAUSE);
        match key {
            NavKey::Up => self.step(items, false),
            NavKey::Down => self.step(items, true),
            NavKey::Home | NavKey::End => match mode {
                NavMode::Search { empty: false, .. } => NavOutcome::Ignored,
                _ => self.go(if *key == NavKey::Home { first(items) } else { last(items) }),
            },
            NavKey::Enter => self.activate(),
            NavKey::Space if searching => NavOutcome::Ignored,
            NavKey::Space if typing => self.type_select(" ", items, now),
            NavKey::Space => self.activate(),
            NavKey::Escape | NavKey::Tab => NavOutcome::Close,
            NavKey::Right => match mode {
                NavMode::Search { at_end: false, .. } => NavOutcome::Ignored,
                _ => NavOutcome::Into,
            },
            NavKey::Left => match mode {
                NavMode::Search { at_start: false, .. } => NavOutcome::Ignored,
                _ => NavOutcome::Out,
            },
            NavKey::Char(_) if searching => NavOutcome::Ignored,
            NavKey::Char(typed) => self.type_select(typed, items, now),
        }
    }

    fn activate(&self) -> NavOutcome {
        self.highlighted.map_or(NavOutcome::Ignored, NavOutcome::Activate)
    }

    fn go(&mut self, index: Option<usize>) -> NavOutcome {
        let Some(index) = index else { return NavOutcome::Ignored };
        self.set(Some(index));
        NavOutcome::Moved
    }

    fn step(&mut self, items: &[NavItem], forward: bool) -> NavOutcome {
        let enabled = enabled(items);
        if enabled.is_empty() {
            return NavOutcome::Ignored;
        }
        let at = self.highlighted.and_then(|index| enabled.iter().position(|&candidate| candidate == index));
        let next = match (at, forward) {
            (None, true) => 0,
            (None, false) => enabled.len() - 1,
            (Some(at), true) => (at + 1) % enabled.len(),
            (Some(at), false) => (at + enabled.len() - 1) % enabled.len(),
        };
        self.go(Some(enabled[next]))
    }

    /// Lights the row that starts with what was typed, from the one after the row lit when the
    /// typing began. The same letter typed again goes on to the next row with it.
    fn type_select(&mut self, typed: &str, items: &[NavItem], now: Instant) -> NavOutcome {
        if self.typed_at.is_none_or(|at| now - at > TYPING_PAUSE) {
            self.typed.clear();
            self.typed_from = self.highlighted;
        }
        self.typed.push_str(&typed.to_lowercase());
        self.typed_at = Some(now);
        let mut letters = self.typed.chars();
        let repeated = letters.next().filter(|first| letters.all(|letter| letter == *first)).map(String::from);
        let found = starting_with(items, &self.typed, self.typed_from)
            .or_else(|| repeated.and_then(|letter| starting_with(items, &letter, self.highlighted)));
        let Some(found) = found else { return NavOutcome::Ignored };
        self.highlighted = Some(found);
        NavOutcome::Moved
    }
}

fn enabled(items: &[NavItem]) -> Vec<usize> {
    items.iter().enumerate().filter(|(_, item)| item.enabled).map(|(index, _)| index).collect()
}

fn first(items: &[NavItem]) -> Option<usize> {
    items.iter().position(|item| item.enabled)
}

fn last(items: &[NavItem]) -> Option<usize> {
    items.iter().rposition(|item| item.enabled)
}

/// The first row that can be picked after `after`, going round, whose label starts with `typed`.
fn starting_with(items: &[NavItem], typed: &str, after: Option<usize>) -> Option<usize> {
    let enabled = enabled(items);
    let start = after.and_then(|after| enabled.iter().position(|&index| index == after)).map_or(0, |at| at + 1);
    let (before, from) = enabled.split_at(start.min(enabled.len()));
    from.iter().chain(before).copied().find(|&index| items[index].label.to_lowercase().starts_with(typed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn key(name: &str) -> NavKey {
        match name {
            "up" => NavKey::Up,
            "down" => NavKey::Down,
            "home" => NavKey::Home,
            "end" => NavKey::End,
            "enter" => NavKey::Enter,
            "space" => NavKey::Space,
            "escape" => NavKey::Escape,
            "tab" => NavKey::Tab,
            "left" => NavKey::Left,
            "right" => NavKey::Right,
            typed => NavKey::Char(typed.to_string()),
        }
    }

    fn outcome(outcome: NavOutcome) -> String {
        match outcome {
            NavOutcome::Moved => "moved".into(),
            NavOutcome::Activate(index) => format!("activate {index}"),
            NavOutcome::Close => "close".into(),
            NavOutcome::Into => "into".into(),
            NavOutcome::Out => "out".into(),
            NavOutcome::Ignored => "ignored".into(),
        }
    }

    fn mode(case: &Value) -> NavMode {
        let Some(search) = case.get("search") else { return NavMode::Menu };
        let flag = |name: &str| search[name].as_bool().unwrap_or(true);
        NavMode::Search { at_start: flag("at_start"), at_end: flag("at_end"), empty: flag("empty") }
    }

    #[test]
    fn follows_the_shared_cases() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../../../../fixtures/navigator.json")).expect("the cases parse");
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let labels: Vec<(String, bool)> = case["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|item| match item.as_str() {
                    Some(label) => (label.to_string(), true),
                    None => (item["label"].as_str().unwrap().to_string(), !item["disabled"].as_bool().unwrap_or(false)),
                })
                .collect();
            let items: Vec<NavItem> =
                labels.iter().map(|(label, enabled)| NavItem::new(label).enabled(*enabled)).collect();
            let mode = mode(&case);
            let mut navigator = Navigator::default();
            let open = &case["open"];
            navigator.open(
                &items,
                open["chosen"].as_u64().map(|index| index as usize),
                open["keys"].as_bool().unwrap_or(false),
            );
            let mut now = Instant::now();
            for (at, step) in case["steps"].as_array().unwrap().iter().enumerate() {
                if let Some(wait) = step["wait"].as_u64() {
                    now += Duration::from_millis(wait);
                }
                if let Some(index) = step["hover"].as_u64() {
                    navigator.hover(index as usize, &items);
                }
                if let Some(index) = step["leave"].as_u64() {
                    navigator.leave(index as usize);
                }
                if let Some(pressed) = step["key"].as_str() {
                    let got = navigator.key_at(&key(pressed), &items, mode, now);
                    if let Some(expected) = step["outcome"].as_str() {
                        assert_eq!(outcome(got), expected, "{name}: step {at}");
                    }
                }
                if let Some(expected) = step.get("highlighted") {
                    let expected = expected.as_u64().map(|index| index as usize);
                    assert_eq!(navigator.highlighted(), expected, "{name}: step {at}");
                }
            }
        }
    }
}
