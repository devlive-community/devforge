//! How fast a model answers: when its first token came and when it was done.

use std::time::{Duration, Instant};

use devforge_ai::Delta;
use serde_json::{Map, Value, json};

/// The time of one request.
pub(crate) struct Pace {
    began: Instant,
    first: Option<Duration>,
}

impl Pace {
    /// Counts from now on.
    pub(crate) fn start() -> Self {
        Self {
            began: Instant::now(),
            first: None,
        }
    }

    /// Hears a part of the answer. When another model begins after the first one failed, what
    /// came before does not count.
    pub(crate) fn hear(&mut self, delta: &Delta) {
        match delta {
            Delta::Start { .. } => self.first = None,
            Delta::Text { .. }
            | Delta::Thinking { .. }
            | Delta::ToolUseStart { .. }
            | Delta::ToolInput { .. } => {
                let began = self.began;
                self.first.get_or_insert_with(|| began.elapsed());
            }
            _ => {}
        }
    }

    /// Puts into `fields` how long it took (`ms`) and, once there was any, its first token
    /// (`first`), in milliseconds.
    pub(crate) fn tell(&self, fields: &mut Map<String, Value>) {
        let millis = |time: Duration| json!(u64::try_from(time.as_millis()).unwrap_or(u64::MAX));
        fields.insert("ms".into(), millis(self.began.elapsed()));
        if let Some(first) = self.first {
            fields.insert("first".into(), millis(first));
        }
    }
}

#[cfg(test)]
#[path = "ai_pace_test.rs"]
mod tests;
