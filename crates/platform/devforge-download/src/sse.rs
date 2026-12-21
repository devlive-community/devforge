//! Server-sent events: splits the text of an `text/event-stream` body into events, piece by
//! piece as it arrives (the format of the HTML standard: `field: value` lines, events ended by
//! a blank line, `:` comments ignored, `data` lines joined with newlines).

/// One event.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SseEvent {
    /// `message` when the stream did not name it.
    pub event: String,
    pub data: String,
    pub id: Option<String>,
    /// Milliseconds the server asks a client to wait before reconnecting.
    pub retry: Option<u64>,
}

/// Collects pieces of a stream and gives out the events they complete.
#[derive(Debug, Default)]
pub struct SseParser {
    /// Bytes after the last line break, waiting for the rest of their line.
    partial: Vec<u8>,
    event: Option<String>,
    data: Vec<String>,
    id: Option<String>,
    retry: Option<u64>,
    /// Whether the previous piece ended with a carriage return, so a line feed starting
    /// this one belongs to it.
    after_cr: bool,
}

impl SseParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes the next piece of the body; returns the events it completes, in order.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<SseEvent> {
        let mut events = Vec::new();
        let mut rest = bytes;
        if self.after_cr && rest.first() == Some(&b'\n') {
            rest = &rest[1..];
        }
        self.after_cr = false;
        while let Some(end) = rest.iter().position(|b| *b == b'\n' || *b == b'\r') {
            self.partial.extend_from_slice(&rest[..end]);
            let line = String::from_utf8_lossy(&std::mem::take(&mut self.partial)).into_owned();
            self.line(&line, &mut events);
            let mut next = end + 1;
            if rest[end] == b'\r' {
                match rest.get(next) {
                    Some(b'\n') => next += 1,
                    None => self.after_cr = true,
                    Some(_) => {}
                }
            }
            rest = &rest[next..];
        }
        self.partial.extend_from_slice(rest);
        events
    }

    /// The stream ended: an event without its closing blank line is dropped, as the standard
    /// says.
    pub fn finish(&mut self) {
        *self = Self::default();
    }

    fn line(&mut self, line: &str, events: &mut Vec<SseEvent>) {
        if line.is_empty() {
            if !self.data.is_empty() {
                events.push(SseEvent {
                    event: self.event.take().unwrap_or_else(|| "message".to_string()),
                    data: std::mem::take(&mut self.data).join("\n"),
                    id: self.id.clone(),
                    retry: self.retry,
                });
            }
            self.event = None;
            self.data.clear();
            return;
        }
        if line.starts_with(':') {
            return;
        }
        let (field, value) = match line.split_once(':') {
            Some((field, value)) => (field, value.strip_prefix(' ').unwrap_or(value)),
            None => (line, ""),
        };
        match field {
            "event" => self.event = Some(value.to_string()),
            "data" => self.data.push(value.to_string()),
            "id" if !value.contains('\0') => self.id = Some(value.to_string()),
            "retry" => {
                if let Ok(millis) = value.parse() {
                    self.retry = Some(millis);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
#[path = "sse_test.rs"]
mod tests;
