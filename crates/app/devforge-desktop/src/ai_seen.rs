//! What a run was told already: a call that reads and gives the very same again is answered
//! with a pointer to the first answer, so that text is neither sent nor paid for twice.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use devforge_ai::agent::{Call, Risk};

/// Shorter answers are given again: the pointer would not save anything.
const WORTH: usize = 600;

/// What stands for an answer the conversation holds already.
pub const TOLD: &str = "(Nothing changed: this very call gave the same before. Its answer is \
further up in this conversation: go by it, do not read it again.)";

#[derive(Default)]
pub struct Seen(HashMap<String, (u64, bool)>);

impl Seen {
    /// `text`, or [`TOLD`] when the conversation holds the same answer of the same call. Asked
    /// once more after that, the text is given: the model may not find it.
    pub fn told(&mut self, call: &Call, text: String) -> String {
        if call.risk != Risk::Read || text.len() < WORTH {
            return text;
        }
        let mut hasher = DefaultHasher::new();
        text.hash(&mut hasher);
        let hash = hasher.finish();
        let known = self
            .0
            .entry(format!("{} {}", call.name, call.input))
            .or_insert((hash, true));
        // Whether the text has to be given: it is new, or was only pointed to the last time.
        let give = known.1 || known.0 != hash;
        *known = (hash, !give);
        if give { text } else { TOLD.into() }
    }

    /// Forgets everything, as when a summary took the conversation's place.
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
#[path = "ai_seen_test.rs"]
mod tests;
