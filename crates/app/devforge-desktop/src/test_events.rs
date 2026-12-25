//! Tests of a run: what a test runner reports while it runs, as a tree of suites and tests.
//!
//! A run configuration type that runs tests (`tests = true`, see [`crate::run_configurations`])
//! has its program write one event per line to its standard output, after [`MARKER`]:
//!
//! ```text
//! ##devforge-test {"event":"started","id":"[class:a.BTest]","parent":"[engine:x]","name":"BTest","kind":"suite"}
//! ##devforge-test {"event":"started","id":"[method:t()]","parent":"[class:a.BTest]","name":"t()","kind":"test","location":{"class":"a.BTest","method":"t"}}
//! ##devforge-test {"event":"finished","id":"[method:t()]","status":"failed","millis":12,"message":"expected: <1> but was: <2>","expected":"1","actual":"2","trace":"…"}
//! ```
//!
//! - `started` (`{id, parent?, name, kind: suite|test, location?}`) adds a node, running;
//!   `location` is the runner's own, handed back to its plugin to find the test's source.
//! - `finished` (`{id, status: passed|failed|skipped|aborted, millis?, message?, trace?,
//!   expected?, actual?}`) ends one.
//!
//! The lines are taken out of the output the console shows; text the program wrote on the same
//! line before the marker stays. Malformed events are dropped. Nodes still running when the
//! program ends become `aborted`.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What starts an event line.
pub const MARKER: &str = "##devforge-test ";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Suite,
    Test,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Running,
    Passed,
    Failed,
    Skipped,
    Aborted,
}

/// A suite or a test.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    pub id: String,
    pub parent: Option<String>,
    pub name: String,
    pub kind: Kind,
    pub status: Status,
    pub millis: Option<u64>,
    pub message: Option<String>,
    pub trace: Option<String>,
    pub expected: Option<String>,
    pub actual: Option<String>,
    pub location: Option<Value>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "event", rename_all = "camelCase")]
enum Event {
    #[serde(rename_all = "camelCase")]
    Started {
        id: String,
        #[serde(default)]
        parent: Option<String>,
        name: String,
        kind: Kind,
        #[serde(default)]
        location: Option<Value>,
    },
    #[serde(rename_all = "camelCase")]
    Finished {
        id: String,
        status: Status,
        #[serde(default)]
        millis: Option<u64>,
        #[serde(default)]
        message: Option<String>,
        #[serde(default)]
        trace: Option<String>,
        #[serde(default)]
        expected: Option<String>,
        #[serde(default)]
        actual: Option<String>,
    },
}

/// The tests of one run, in the order they started.
#[derive(Debug, Default)]
pub struct TestTree {
    nodes: Vec<Node>,
    index: HashMap<String, usize>,
}

impl TestTree {
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    /// Applies the event `text` (what follows [`MARKER`]); the node it changed.
    pub fn apply(&mut self, text: &str) -> Option<Node> {
        match serde_json::from_str::<Event>(text.trim()).ok()? {
            Event::Started {
                id,
                parent,
                name,
                kind,
                location,
            } => {
                let node = Node {
                    id: id.clone(),
                    parent,
                    name,
                    kind,
                    status: Status::Running,
                    millis: None,
                    message: None,
                    trace: None,
                    expected: None,
                    actual: None,
                    location,
                };
                match self.index.get(&id) {
                    // Started again (a rerun of a dynamic test): starts afresh in place.
                    Some(&at) => self.nodes[at] = node.clone(),
                    None => {
                        self.index.insert(id, self.nodes.len());
                        self.nodes.push(node.clone());
                    }
                }
                Some(node)
            }
            Event::Finished {
                id,
                status,
                millis,
                message,
                trace,
                expected,
                actual,
            } => {
                let node = &mut self.nodes[*self.index.get(&id)?];
                node.status = if status == Status::Running {
                    Status::Aborted
                } else {
                    status
                };
                node.millis = millis;
                node.message = message;
                node.trace = trace;
                node.expected = expected;
                node.actual = actual;
                Some(node.clone())
            }
        }
    }

    /// Ends the nodes still running as aborted, as the program ended; those it changed.
    pub fn abort_running(&mut self) -> Vec<Node> {
        self.nodes
            .iter_mut()
            .filter(|node| node.status == Status::Running)
            .map(|node| {
                node.status = Status::Aborted;
                node.clone()
            })
            .collect()
    }
}

/// Splits a program's standard output into the text the console shows and event lines.
///
/// Text is let through as it comes, except a line that may still turn out to hold the marker,
/// which waits for its end.
#[derive(Debug, Default)]
pub struct Splitter {
    pending: String,
}

/// What a piece of output held.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Split {
    pub text: String,
    pub events: Vec<String>,
}

impl Splitter {
    /// Takes `chunk`: the text to show now and the events it completed.
    pub fn push(&mut self, chunk: &str) -> Split {
        self.pending.push_str(chunk);
        let mut split = Split::default();
        while let Some(end) = self.pending.find('\n') {
            let line: String = self.pending.drain(..=end).collect();
            match line.find(MARKER) {
                Some(at) => {
                    split.text.push_str(&line[..at]);
                    split
                        .events
                        .push(line[at + MARKER.len()..].trim_end().to_string());
                }
                None => split.text.push_str(&line),
            }
        }
        // A partial line goes out unless it may be the start of the marker.
        if !self.pending.contains('#') {
            split.text.push_str(&self.pending);
            self.pending.clear();
        }
        split
    }

    /// What is left once the output ended.
    pub fn finish(&mut self) -> Split {
        let rest = std::mem::take(&mut self.pending);
        match rest.find(MARKER) {
            Some(at) => Split {
                text: rest[..at].to_string(),
                events: vec![rest[at + MARKER.len()..].trim_end().to_string()],
            },
            None => Split {
                text: rest,
                events: Vec::new(),
            },
        }
    }
}

#[cfg(test)]
#[path = "test_events_test.rs"]
mod tests;
