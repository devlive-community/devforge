//! Language injection: a piece of one language inside a file of another, such as JSON in a YAML
//! block scalar. The file's structure provider (the host) marks where the pieces are; the
//! provider of the injected language reads them as a text of its own; the core moves its answer
//! back onto the host's text, where it takes the place of the host's colors for those pieces.
//!
//! A plugin asks for injections without code, by contributing to [`INJECTOR_POINT`]:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.languageInjector"]]
//! id = "json-in-yaml"
//! host = "yaml"          # the language of the host provider
//! language = "json"      # the language of the pieces
//! place = "value"        # where in the host, as the host provider understands it
//! pattern = "*.json"     # optional, which of those places, as the host understands it
//! ```
//!
//! The host provider hears the injectors meant for it as `injectors`
//! (`[{language, place, pattern}]`) in its `analyze` arguments, and may answer, beside its
//! structure, `injections`: `[{language, pieces, prefix?, suffix?, separator?}]`. `pieces` are
//! `[start, end]` byte ranges of the host's text, in order and apart; the injected text is
//! `prefix`, the pieces one after another with `separator` between them, then `suffix`. A host
//! may mark injections of its own accord
//! too. Each injected text goes to the structure provider whose language it names, with the
//! path `<host path>#<n>` and `injected: true`; its folds, selection ranges, pairs, problems
//! and colors come back on the host's text. Its outline does not, and injections inside
//! injected text are not followed.
//!
//! Language services that say `injected = true` complete, explain and navigate injected text of
//! their language the same way (see [`crate::language_services`]).

use devforge_base::{Error, PluginId, Result};
use serde::Deserialize;
use serde_json::Value;

use crate::structure::{RawDiagnostic, RawHighlight, RawPair, RawSpan, RawStructure};

/// The platform's extension point for injectors.
pub const INJECTOR_POINT: &str = "org.devlive.devforge.platform.languageInjector";
/// The most injections followed in one file.
pub const MAX_INJECTIONS: usize = 256;

/// One injector, as its plugin's manifest contributes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InjectorDef {
    pub plugin: PluginId,
    /// The language of the host provider.
    pub host: String,
    /// The language of the injected pieces.
    pub language: String,
    pub place: String,
    pub pattern: Option<String>,
}

#[derive(Debug, Deserialize)]
struct InjectorPayload {
    host: String,
    language: String,
    place: String,
    #[serde(default)]
    pattern: Option<String>,
}

/// An injector extension of `plugin`.
pub fn injector_def(plugin: &PluginId, payload: &Value) -> Result<InjectorDef> {
    let parsed: InjectorPayload = serde_json::from_value(payload.clone()).map_err(|e| {
        Error::new("plugin.contribution.invalid")
            .with("plugin", plugin.as_str())
            .with("contribution", INJECTOR_POINT)
            .with("reason", e.to_string())
    })?;
    Ok(InjectorDef {
        plugin: plugin.clone(),
        host: parsed.host,
        language: parsed.language,
        place: parsed.place,
        pattern: parsed.pattern,
    })
}

/// A piece of injected text, as the host marks it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct RawInjection {
    pub language: String,
    pub pieces: Vec<RawSpan>,
    pub prefix: String,
    pub suffix: String,
    /// What stands between two pieces.
    pub separator: String,
}

/// The injected text of one injection and how its offsets map onto the host's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fragment {
    pub text: String,
    /// `(host start, host end, start in text)` for each piece.
    pieces: Vec<(u32, u32, u32)>,
}

impl Fragment {
    /// The text of `injection` in `host`, if its pieces are ranges of it on character
    /// boundaries, in order and apart.
    pub fn new(host: &str, injection: &RawInjection) -> Option<Self> {
        let mut text = injection.prefix.clone();
        let mut pieces = Vec::with_capacity(injection.pieces.len());
        let mut last = 0;
        for &(start, end) in &injection.pieces {
            if start < last || end < start {
                return None;
            }
            if !pieces.is_empty() {
                text.push_str(&injection.separator);
            }
            let piece = host.get(usize::try_from(start).ok()?..usize::try_from(end).ok()?)?;
            pieces.push((start, end, u32::try_from(text.len()).ok()?));
            text.push_str(piece);
            last = end;
        }
        if pieces.is_empty() {
            return None;
        }
        text.push_str(&injection.suffix);
        Some(Self { text, pieces })
    }

    /// The host offset of `offset` of the text. At the seam of two pieces, a start goes to the
    /// later piece and an end to the earlier; in the prefix, a separator or the suffix it goes
    /// to a piece next to it.
    fn point(&self, offset: u32, start: bool) -> u32 {
        let (first, last) = (self.pieces[0], self.pieces[self.pieces.len() - 1]);
        if offset <= first.2 {
            return first.0;
        }
        for &(from, to, at) in &self.pieces {
            let end = at + (to - from);
            if offset < at {
                return from;
            }
            if offset < end || (offset == end && !start) {
                return from + (offset - at);
            }
        }
        last.1
    }

    /// The host range of `[start, end]` of the text; an empty one stays empty.
    pub fn span(&self, (start, end): RawSpan) -> Option<RawSpan> {
        if end < start {
            return None;
        }
        let from = self.point(start, true);
        if start == end {
            return Some((from, from));
        }
        let to = self.point(end, false);
        (from <= to).then_some((from, to))
    }

    /// The host ranges `[start, end]` of the text covers, one for each piece it touches;
    /// none for what lies only in the prefix or the suffix.
    pub fn split(&self, (start, end): RawSpan) -> Vec<RawSpan> {
        self.pieces
            .iter()
            .filter_map(|&(from, to, at)| {
                let (lo, hi) = (start.max(at), end.min(at + (to - from)));
                (lo < hi).then(|| (from + (lo - at), from + (hi - at)))
            })
            .collect()
    }

    /// The offset in the text of the host's `offset`, in a piece or at either end of one.
    pub fn inside(&self, offset: u32) -> Option<u32> {
        self.pieces
            .iter()
            .find(|&&(from, to, _)| from <= offset && offset <= to)
            .map(|&(from, _, at)| at + (offset - from))
    }

    /// The host range of `[start, end]` of the text when one piece holds all of it.
    pub fn within(&self, (start, end): RawSpan) -> Option<RawSpan> {
        self.pieces
            .iter()
            .find(|&&(from, to, at)| at <= start && start <= end && end <= at + (to - from))
            .map(|&(from, _, at)| (from + (start - at), from + (end - at)))
    }

    /// The host ranges of the pieces.
    pub fn pieces(&self) -> impl Iterator<Item = RawSpan> + '_ {
        self.pieces.iter().map(|&(from, to, _)| (from, to))
    }
}

/// Moves the structure `injected` of `fragment`, from `plugin`, onto the host structure `host`:
/// its colors take the place of the host's over the pieces.
pub fn merge(
    host: &mut RawStructure,
    fragment: &Fragment,
    plugin: &PluginId,
    injected: RawStructure,
) {
    let spans = |list: Vec<RawSpan>| -> Vec<RawSpan> {
        list.into_iter().filter_map(|s| fragment.span(s)).collect()
    };
    host.folds.extend(spans(injected.folds));
    host.ranges.extend(spans(injected.ranges));
    host.pairs
        .extend(injected.pairs.into_iter().filter_map(|p| {
            Some(RawPair {
                open: fragment.span(p.open)?,
                close: fragment.span(p.close)?,
            })
        }));
    host.diagnostics
        .extend(injected.diagnostics.into_iter().filter_map(|d| {
            let (start, end) = fragment.span((d.start, d.end))?;
            Some(RawDiagnostic {
                start,
                end,
                plugin: Some(plugin.clone()),
                ..d
            })
        }));
    let Some(colors) = injected.highlights else {
        return;
    };
    let pieces: Vec<RawSpan> = fragment.pieces().collect();
    let list = host.highlights.get_or_insert_with(Vec::new);
    for highlight in list.iter_mut() {
        highlight.spans = cut(&highlight.spans, &pieces);
    }
    for color in colors {
        let spans: Vec<u32> = color
            .spans
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|&[start, end]| fragment.split((start, end)))
            .flat_map(|(start, end)| [start, end])
            .collect();
        match list.iter_mut().find(|h| h.style == color.style) {
            Some(same) => same.spans.extend(spans),
            None => list.push(RawHighlight {
                style: color.style,
                spans,
            }),
        }
    }
}

/// The flat `[start, end, …]` ranges `spans` without what `pieces` (in order) cover.
fn cut(spans: &[u32], pieces: &[RawSpan]) -> Vec<u32> {
    let mut out = Vec::with_capacity(spans.len());
    for &[mut start, end] in spans.as_chunks::<2>().0 {
        for &(from, to) in pieces {
            if to <= start || from >= end {
                continue;
            }
            if from > start {
                out.extend([start, from]);
            }
            start = start.max(to);
        }
        if start < end {
            out.extend([start, end]);
        }
    }
    out
}

#[cfg(test)]
#[path = "injection_test.rs"]
mod tests;
