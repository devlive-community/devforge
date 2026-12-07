//! Keymaps: which key sequences run which actions.
//!
//! A keystroke is modifiers plus one key, written `Ctrl+Alt+Shift+Cmd+K` in that order; a
//! sequence is one keystroke or a chord of two separated by a space (`Ctrl+K Ctrl+S`).
//! Defaults come from the actions themselves, where `CmdOrCtrl` means Cmd on macOS and Ctrl
//! elsewhere; the user's keymap overrides an action's defaults as a whole (an empty list
//! unbinds it). Two actions conflict when one's sequence equals the other's, or is the first
//! keystroke of the other's chord (the chord could never be typed). `when` conditions are not
//! taken into account: actions that are never available together may share keys, and the
//! conflict is still shown so the user decides.

use std::collections::BTreeMap;
use std::fmt;

use devforge_base::{Error, Result};
use serde::Serialize;

/// Keystrokes a sequence holds at most.
pub const MAX_CHORD: usize = 2;

/// The keyboard conventions keystrokes are read with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyOs {
    Mac,
    Other,
}

impl KeyOs {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::Mac
        } else {
            Self::Other
        }
    }
}

/// Named keys and the spellings accepted for them.
const NAMED: [(&str, &[&str]); 21] = [
    ("Enter", &["enter", "return"]),
    ("Escape", &["escape", "esc"]),
    ("Tab", &["tab"]),
    ("Space", &["space"]),
    ("Backspace", &["backspace"]),
    ("Delete", &["delete", "del"]),
    ("Insert", &["insert", "ins"]),
    ("Up", &["up", "arrowup"]),
    ("Down", &["down", "arrowdown"]),
    ("Left", &["left", "arrowleft"]),
    ("Right", &["right", "arrowright"]),
    ("Home", &["home"]),
    ("End", &["end"]),
    ("PageUp", &["pageup"]),
    ("PageDown", &["pagedown"]),
    ("Plus", &["plus"]),
    // Punctuation is written as itself.
    ("-", &["minus"]),
    (",", &["comma"]),
    (".", &["period"]),
    ("/", &["slash"]),
    ("=", &["equal"]),
];

/// Characters a key may be besides letters and digits.
const PUNCTUATION: &str = "`-=[]\\;',./";

fn key_name(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    if let Some((name, _)) = NAMED
        .iter()
        .find(|(_, names)| names.contains(&lower.as_str()))
    {
        return Some((*name).to_string());
    }
    if let Some(number) = lower.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) {
        return (1..=24).contains(&number).then(|| format!("F{number}"));
    }
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_alphanumeric() => Some(c.to_ascii_uppercase().to_string()),
        (Some(c), None) if PUNCTUATION.contains(c) => Some(c.to_string()),
        _ => None,
    }
}

/// Modifiers and one key.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Keystroke {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Cmd on macOS, the Windows or Super key elsewhere.
    pub meta: bool,
    pub key: String,
}

impl Keystroke {
    /// `keymap.keystroke.invalid` (`keystroke`) for an unknown modifier or key, a doubled
    /// modifier or a missing key.
    pub fn parse(text: &str, os: KeyOs) -> Result<Self> {
        let invalid = || Error::new("keymap.keystroke.invalid").with("keystroke", text);
        let parts: Vec<&str> = text.split('+').map(str::trim).collect();
        // `Ctrl++` is Ctrl and the plus key.
        let (modifiers, key) = match parts.as_slice() {
            [rest @ .., "", ""] if !rest.is_empty() => (rest, "+"),
            [rest @ .., key] => (rest, *key),
            [] => return Err(invalid()),
        };
        let mut stroke = Self {
            ctrl: false,
            alt: false,
            shift: false,
            meta: false,
            key: if key == "+" {
                "Plus".into()
            } else {
                key_name(key).ok_or_else(invalid)?
            },
        };
        for modifier in modifiers {
            let flag = match modifier.to_ascii_lowercase().as_str() {
                "cmdorctrl" | "commandorcontrol" => match os {
                    KeyOs::Mac => &mut stroke.meta,
                    KeyOs::Other => &mut stroke.ctrl,
                },
                "ctrl" | "control" => &mut stroke.ctrl,
                "alt" | "option" => &mut stroke.alt,
                "shift" => &mut stroke.shift,
                "cmd" | "command" | "meta" | "super" | "win" => &mut stroke.meta,
                _ => return Err(invalid()),
            };
            if *flag {
                return Err(invalid());
            }
            *flag = true;
        }
        Ok(stroke)
    }

    /// Whether the keystroke has a modifier other than Shift (a plain key types text).
    pub fn has_command_modifier(&self) -> bool {
        self.ctrl || self.alt || self.meta
    }
}

impl fmt::Display for Keystroke {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (on, name) in [
            (self.ctrl, "Ctrl+"),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
            (self.meta, "Cmd+"),
        ] {
            if on {
                f.write_str(name)?;
            }
        }
        f.write_str(&self.key)
    }
}

/// One keystroke or a chord.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct KeySequence(Vec<Keystroke>);

impl KeySequence {
    /// `keymap.sequence.invalid` (`sequence`) when empty or longer than [`MAX_CHORD`].
    pub fn parse(text: &str, os: KeyOs) -> Result<Self> {
        let strokes = text
            .split_whitespace()
            .map(|stroke| Keystroke::parse(stroke, os))
            .collect::<Result<Vec<_>>>()?;
        if strokes.is_empty() || strokes.len() > MAX_CHORD {
            return Err(Error::new("keymap.sequence.invalid").with("sequence", text));
        }
        Ok(Self(strokes))
    }

    pub fn strokes(&self) -> &[Keystroke] {
        &self.0
    }

    /// Whether `self` is `other` or its start.
    pub fn is_prefix_of(&self, other: &Self) -> bool {
        other.0.starts_with(&self.0)
    }
}

impl fmt::Display for KeySequence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, stroke) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str(" ")?;
            }
            write!(f, "{stroke}")?;
        }
        Ok(())
    }
}

/// Actions that cannot all be reached with `sequence`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Conflict {
    /// The shorter of the clashing sequences.
    pub sequence: String,
    /// Sorted.
    pub actions: Vec<String>,
}

/// Default and user bindings of actions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Keymap {
    defaults: BTreeMap<String, Vec<KeySequence>>,
    user: BTreeMap<String, Vec<KeySequence>>,
}

impl Keymap {
    pub fn new(
        defaults: BTreeMap<String, Vec<KeySequence>>,
        user: BTreeMap<String, Vec<KeySequence>>,
    ) -> Self {
        Self { defaults, user }
    }

    pub fn defaults(&self, action: &str) -> &[KeySequence] {
        self.defaults.get(action).map_or(&[], Vec::as_slice)
    }

    /// What runs `action`: the user's bindings if they set any, else its defaults.
    pub fn effective(&self, action: &str) -> &[KeySequence] {
        self.user
            .get(action)
            .or_else(|| self.defaults.get(action))
            .map_or(&[], Vec::as_slice)
    }

    pub fn is_customized(&self, action: &str) -> bool {
        self.user.contains_key(action)
    }

    /// Every effective binding, as `(sequence, action)`, sorted.
    pub fn bindings(&self) -> Vec<(KeySequence, String)> {
        let mut actions: Vec<&String> = self.defaults.keys().chain(self.user.keys()).collect();
        actions.sort();
        actions.dedup();
        let mut bindings: Vec<(KeySequence, String)> = actions
            .into_iter()
            .flat_map(|action| {
                self.effective(action)
                    .iter()
                    .map(move |sequence| (sequence.clone(), action.clone()))
            })
            .collect();
        bindings.sort();
        bindings.dedup();
        bindings
    }

    /// Clashing bindings, sorted by sequence.
    pub fn conflicts(&self) -> Vec<Conflict> {
        let bindings = self.bindings();
        let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (i, (a, first)) in bindings.iter().enumerate() {
            for (b, second) in &bindings[i + 1..] {
                if first == second {
                    continue;
                }
                let shorter = if a.is_prefix_of(b) {
                    a
                } else if b.is_prefix_of(a) {
                    b
                } else {
                    continue;
                };
                let actions = found.entry(shorter.to_string()).or_default();
                actions.extend([first.clone(), second.clone()]);
            }
        }
        found
            .into_iter()
            .map(|(sequence, mut actions)| {
                actions.sort();
                actions.dedup();
                Conflict { sequence, actions }
            })
            .collect()
    }

    /// The other actions `sequence` would clash with if `action` had it.
    pub fn clashes(&self, action: &str, sequence: &KeySequence) -> Vec<String> {
        let mut found: Vec<String> = self
            .bindings()
            .into_iter()
            .filter(|(other, owner)| {
                owner != action && (other.is_prefix_of(sequence) || sequence.is_prefix_of(other))
            })
            .map(|(_, owner)| owner)
            .collect();
        found.sort();
        found.dedup();
        found
    }
}

#[cfg(test)]
#[path = "keymap_test.rs"]
mod tests;
