//! The schema chosen for a file, and asking it.

use std::sync::Arc;

use crate::instance::Span;
use crate::schemas::{Loader, Settings, Status};
use crate::set::SchemaSet;

/// How many rounds of loading the schemas a schema refers to one answer may take.
const MAX_ROUNDS: usize = 4;

/// The schema of a file, if it has one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chosen {
    pub url: String,
    pub status: Status,
    /// Where the file itself names it.
    pub at: Option<Span>,
}

impl Chosen {
    /// The schema for the file at `path`, which names `declared` itself (if it does).
    pub fn of(
        loader: &Arc<Loader>,
        settings: &Settings,
        path: &str,
        declared: Option<(String, Span)>,
    ) -> Option<Self> {
        let url = declared.as_ref().map(|(url, _)| url.as_str());
        let url = loader.choose(path, url, settings)?;
        let status = loader.ensure(&url, settings.download);
        let at = declared.map(|(_, at)| at);
        Some(Self { url, status, at })
    }

    /// Asks `question` of the schemas loaded, and again with those it found missing, as long
    /// as they are there at once. It answers with what is missing.
    pub fn ask<T>(
        &self,
        loader: &Arc<Loader>,
        settings: &Settings,
        question: impl Fn(&SchemaSet, &str) -> (T, Vec<String>),
    ) -> Option<T> {
        if self.status != Status::Ready {
            return None;
        }
        for round in 1.. {
            let (answer, missing) = question(&loader.state().set, &self.url);
            let ready = |url: &&String| loader.ensure(url, settings.download) == Status::Ready;
            let loaded = missing.iter().filter(ready).count();
            if loaded == 0 || round >= MAX_ROUNDS {
                return Some(answer);
            }
        }
        None
    }
}
