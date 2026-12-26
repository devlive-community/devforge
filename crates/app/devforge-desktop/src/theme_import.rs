//! Makes a color theme of a file written for another editor: a JSON theme (`colors` and
//! `tokenColors`, comments allowed, `include` followed) or a TextMate one (`.tmTheme`). Such
//! files know other names for the parts of a window and for kinds of code; what a file does not
//! say is mixed from its text and background colors, or left to the platform's theme.

use std::collections::BTreeMap;
use std::path::Path;

use devforge_base::{Error, Result};
use serde_json::{Map, Value, json};

use crate::themes::Base;

/// The most a theme file may have: any real one is far smaller.
const MAX_BYTES: u64 = 4 * 1024 * 1024;

/// How many files may include one another.
const MAX_INCLUDES: usize = 8;

/// A theme made of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Imported {
    pub name: String,
    pub base: Base,
    pub colors: BTreeMap<String, String>,
}

/// Reads the theme file at `path`: `theme.import.unreadable` (`path`, `reason`) if it cannot
/// be read, `theme.import.unknown` (`path`) if it is no color theme.
pub fn read(path: &Path) -> Result<Imported> {
    let theme = load(path, MAX_INCLUDES)?;
    let (colors, rules) = (table(&theme, "colors"), rules(&theme));
    if colors.is_empty() && rules.is_empty() {
        return Err(Error::new("theme.import.unknown").with("path", path.display().to_string()));
    }
    let name = theme["name"].as_str().map(str::trim).unwrap_or_default();
    let name = match name {
        "" => path
            .file_stem()
            .map(|stem| stem.to_string_lossy().replace("-color-theme", ""))
            .unwrap_or_default(),
        name => name.to_string(),
    };
    Ok(convert(name, theme["type"].as_str(), &colors, &rules))
}

/// The theme at `path` as JSON, with what it includes under it.
fn load(path: &Path, includes: usize) -> Result<Value> {
    let unreadable = |reason: String| {
        Error::new("theme.import.unreadable")
            .with("path", path.display().to_string())
            .with("reason", reason)
    };
    let size = std::fs::metadata(path)
        .map_err(|e| unreadable(e.to_string()))?
        .len();
    if size > MAX_BYTES {
        return Err(Error::new("theme.import.unknown").with("path", path.display().to_string()));
    }
    let bytes = std::fs::read(path).map_err(|e| unreadable(e.to_string()))?;
    let text = String::from_utf8_lossy(&bytes);
    let text = text.trim_start_matches('\u{feff}').trim_start();
    if text.starts_with('<') || bytes.starts_with(b"bplist") {
        return plist::from_bytes(&bytes).map_err(|e| unreadable(e.to_string()));
    }
    let mut theme: Value =
        serde_json::from_str(&plain_json(text)).map_err(|e| unreadable(e.to_string()))?;
    let Some(include) = theme["include"].as_str().map(ToString::to_string) else {
        return Ok(theme);
    };
    let Some(left) = includes.checked_sub(1) else {
        return Err(unreadable(include));
    };
    let under = load(&path.with_file_name(&include), left)?;
    let mut colors = table(&under, "colors");
    colors.extend(table(&theme, "colors"));
    let mut tokens = rules(&under);
    tokens.extend(rules(&theme));
    if theme["type"].is_null() {
        theme["type"] = under["type"].clone();
    }
    theme["colors"] = Value::Object(colors);
    theme["tokenColors"] = Value::Array(tokens);
    Ok(theme)
}

/// `text` without its comments and the commas before a closing bracket.
fn plain_json(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    // Where a comma was written that a closing bracket would make one too many.
    let mut comma = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                comma = None;
                out.push(c);
                while let Some(c) = chars.next() {
                    out.push(c);
                    match c {
                        '\\' => out.extend(chars.next()),
                        '"' => break,
                        _ => {}
                    }
                }
            }
            '/' if chars.peek() == Some(&'/') => while chars.next_if(|c| *c != '\n').is_some() {},
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
            }
            ',' => {
                comma = Some(out.len());
                out.push(c);
            }
            '}' | ']' => {
                if let Some(at) = comma.take() {
                    out.remove(at);
                }
                out.push(c);
            }
            c => {
                if !c.is_whitespace() {
                    comma = None;
                }
                out.push(c);
            }
        }
    }
    out
}

fn table(theme: &Value, key: &str) -> Map<String, Value> {
    theme[key].as_object().cloned().unwrap_or_default()
}

/// What the theme says of kinds of code: `[{scope, settings: {foreground}}]`.
fn rules(theme: &Value) -> Vec<Value> {
    ["tokenColors", "settings"]
        .iter()
        .find_map(|key| theme[*key].as_array().cloned())
        .unwrap_or_default()
}

/// A color with its opacity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Color([u8; 4]);

impl Color {
    fn parse(text: &str) -> Option<Self> {
        let hex = text.trim().strip_prefix('#')?;
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let digits: String = match hex.len() {
            3 | 4 => hex.chars().flat_map(|c| [c, c]).collect(),
            6 | 8 => hex.to_string(),
            _ => return None,
        };
        let channel = |i: usize| {
            digits
                .get(i..i + 2)
                .map_or(Some(255), |pair| u8::from_str_radix(pair, 16).ok())
        };
        Some(Self([channel(0)?, channel(2)?, channel(4)?, channel(6)?]))
    }

    /// `share` percent of `other` in this color.
    fn mix(self, other: Self, share: u32) -> Self {
        let mut out = [255; 4];
        for (i, channel) in out.iter_mut().enumerate().take(3) {
            let (a, b) = (u32::from(self.0[i]), u32::from(other.0[i]));
            *channel = u8::try_from((a * (100 - share) + b * share + 50) / 100).unwrap_or(255);
        }
        Self(out)
    }

    /// How it looks over `under`.
    fn over(self, under: Self) -> Self {
        under.mix(self, u32::from(self.0[3]) * 100 / 255)
    }

    /// The relative luminance, by WCAG.
    fn luminance(self) -> f64 {
        let [r, g, b] = [self.0[0], self.0[1], self.0[2]].map(|channel| {
            let c = f64::from(channel) / 255.0;
            if c <= 0.040_45 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    fn contrast(self, other: Self) -> f64 {
        let (a, b) = (self.luminance() + 0.05, other.luminance() + 0.05);
        if a > b { a / b } else { b / a }
    }

    fn text(self) -> String {
        let [r, g, b, a] = self.0;
        if a == 255 {
            format!("#{r:02x}{g:02x}{b:02x}")
        } else {
            format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
        }
    }
}

const WHITE: Color = Color([255; 4]);
const BLACK: Color = Color([0, 0, 0, 255]);

/// The kinds of code the platform colors, with the scopes to look for, the closest first.
const SYNTAX: [(&str, &[&str]); 9] = [
    (
        "keyword",
        &["keyword.control", "keyword", "storage.type", "storage"],
    ),
    ("string", &["string.quoted", "string"]),
    ("number", &["constant.numeric", "constant"]),
    ("comment", &["comment.line", "comment"]),
    (
        "type",
        &[
            "entity.name.type.class",
            "entity.name.class",
            "support.class",
            "support.type",
        ],
    ),
    (
        "type-parameter",
        &[
            "entity.name.type.parameter",
            "entity.name.type",
            "support.type",
        ],
    ),
    ("function", &["entity.name.function", "support.function"]),
    (
        "property",
        &[
            "variable.other.property",
            "variable.other.member",
            "support.variable.property",
            "variable",
        ],
    ),
    (
        "annotation",
        &[
            "storage.type.annotation",
            "entity.name.function.decorator",
            "meta.decorator",
        ],
    ),
];

/// The color `rules` give code of `scope`: of the closest rule, the last of equals.
fn of_scope(rules: &[Value], scope: &str) -> Option<Color> {
    let mut best: Option<(usize, Color)> = None;
    for rule in rules {
        let Some(color) = rule["settings"]["foreground"]
            .as_str()
            .and_then(Color::parse)
        else {
            continue;
        };
        let selectors: Vec<&str> = match &rule["scope"] {
            Value::String(text) => text.split(',').collect(),
            Value::Array(list) => list.iter().filter_map(Value::as_str).collect(),
            _ => continue,
        };
        // Rules for code inside other code are about less than all of it.
        let closest = selectors
            .iter()
            .map(|selector| selector.trim())
            .filter(|selector| {
                scope
                    .strip_prefix(selector)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
            })
            .map(str::len)
            .filter(|length| *length > 0)
            .max();
        if let Some(length) = closest
            && best.is_none_or(|(of_best, _)| length >= of_best)
        {
            best = Some((length, color));
        }
    }
    best.map(|(_, color)| color)
}

fn convert(
    name: String,
    kind: Option<&str>,
    colors: &Map<String, Value>,
    rules: &[Value],
) -> Imported {
    // TextMate's files say the editor's colors in a rule for no scope.
    let general = rules
        .iter()
        .find(|rule| rule["scope"].is_null())
        .map_or(&Value::Null, |rule| &rule["settings"]);
    let given = |keys: &[&str]| {
        keys.iter()
            .find_map(|key| colors.get(*key)?.as_str().and_then(Color::parse))
    };
    let of_general = |key: &str| general[key].as_str().and_then(Color::parse);

    let background = given(&["editor.background"]).or_else(|| of_general("background"));
    let light = match (kind, background) {
        (Some("light" | "hcLight" | "hc-light"), _) => true,
        (Some("dark" | "hc" | "hcDark" | "hc-black"), _) => false,
        (_, Some(background)) => background.luminance() > 0.4,
        _ => false,
    };
    let (paper, ink) = if light {
        (WHITE, BLACK)
    } else {
        (Color([30, 30, 30, 255]), WHITE)
    };
    let surface = background.map_or(paper, |color| color.over(paper));
    let fg = given(&["editor.foreground", "foreground"])
        .or_else(|| of_general("foreground"))
        .map_or_else(|| surface.mix(ink, 85), |color| color.over(surface));
    // As the file has it, over the editor's background; else so much of the text's color.
    let part = |keys: &[&str], share: u32| {
        given(keys).map_or_else(|| surface.mix(fg, share), |color| color.over(surface))
    };
    // Lines a theme hides have to show here, where nothing else divides the parts.
    let line = |keys: &[&str], share: u32| {
        let color = part(keys, share);
        if color.contrast(surface) < 1.1 {
            surface.mix(fg, share)
        } else {
            color
        }
    };

    let function = of_scope(rules, "entity.name.function");
    let primary = given(&["button.background", "focusBorder", "textLink.foreground"])
        .map(|color| color.over(surface))
        .filter(|color| color.contrast(surface) >= 1.5)
        .or(function)
        .unwrap_or_else(|| surface.mix(fg, 70));
    let on_primary = given(&["button.foreground"])
        .filter(|color| color.contrast(primary) >= 3.0)
        .unwrap_or(if WHITE.contrast(primary) >= BLACK.contrast(primary) {
            WHITE
        } else {
            BLACK
        });

    let mut out = BTreeMap::new();
    let mut set = |token: &str, color: Color| {
        out.insert(token.to_string(), color.text());
    };
    set("surface", surface);
    set(
        "bg",
        part(
            &["sideBar.background", "editorGroupHeader.tabsBackground"],
            3,
        ),
    );
    set(
        "chrome",
        part(
            &[
                "titleBar.activeBackground",
                "activityBar.background",
                "sideBar.background",
            ],
            6,
        ),
    );
    set(
        "surface-2",
        part(&["input.background", "editorWidget.background"], 6),
    );
    set(
        "elevated",
        part(
            &[
                "menu.background",
                "dropdown.background",
                "editorWidget.background",
            ],
            8,
        ),
    );
    set("fg", fg);
    set("fg-muted", fg.mix(surface, 25));
    set("fg-subtle", fg.mix(surface, 42));
    set(
        "border",
        line(
            &["panel.border", "sideBar.border", "editorGroup.border"],
            16,
        ),
    );
    set(
        "border-strong",
        line(&["input.border", "dropdown.border"], 32),
    );
    set("hover", Color([fg.0[0], fg.0[1], fg.0[2], 18]));
    set("active", Color([fg.0[0], fg.0[1], fg.0[2], 34]));
    set("scrollbar", Color([fg.0[0], fg.0[1], fg.0[2], 50]));
    set("primary", primary);
    set("primary-hover", primary.mix(ink, 14));
    set("primary-soft", surface.mix(primary, 24));
    set("fg-on-primary", on_primary);
    set("ring", primary);
    for (token, keys) in [
        (
            "success",
            [
                "gitDecoration.addedResourceForeground",
                "terminal.ansiGreen",
            ],
        ),
        (
            "warning",
            ["editorWarning.foreground", "terminal.ansiYellow"],
        ),
        ("danger", ["editorError.foreground", "terminal.ansiRed"]),
        ("info", ["editorInfo.foreground", "terminal.ansiBlue"]),
    ] {
        if let Some(color) = given(&keys).map(|color| color.over(surface)) {
            set(token, color);
            set(&format!("{token}-soft"), surface.mix(color, 20));
            if token == "danger" {
                set("danger-hover", color.mix(ink, 14));
            }
        }
    }
    for color in [
        "Black", "Red", "Green", "Yellow", "Blue", "Magenta", "Cyan", "White",
    ] {
        for (kind, bright) in [("ansi", ""), ("ansiBright", "bright-")] {
            if let Some(found) = given(&[&format!("terminal.{kind}{color}")]) {
                set(
                    &format!("ansi-{bright}{}", color.to_lowercase()),
                    found.over(surface),
                );
            }
        }
    }
    for (token, scopes) in SYNTAX {
        let found = scopes.iter().find_map(|scope| of_scope(rules, scope));
        // An annotation without a color of its own is a word of the language.
        let found = found.or_else(|| {
            (token == "annotation")
                .then(|| of_scope(rules, "keyword"))
                .flatten()
        });
        set(
            &format!("syntax-{token}"),
            found.map_or(fg, |color| color.over(surface)),
        );
    }
    Imported {
        name,
        base: if light { Base::Light } else { Base::Dark },
        colors: out,
    }
}

/// The theme as it is kept (see [`crate::themes::Themes::load_own`]).
pub fn kept(theme: &Imported) -> Value {
    json!({ "name": theme.name, "base": theme.base, "colors": theme.colors })
}

#[cfg(test)]
#[path = "theme_import_test.rs"]
mod tests;
