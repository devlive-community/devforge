//! Background tasks.
//!
//! Anything that may take longer than a moment (importing a project, indexing, downloading a
//! JDK, running a build) runs as a task: it reports progress and log lines, can be cancelled
//! cooperatively, and ends in a final state the UI can show. Every change is published on
//! [`TASK_EVENTS`] so views update live.

mod history;
mod manager;

pub use history::{HistoryEntry, TaskHistory};
pub use manager::{
    LogLevel, LogLine, LogMessage, TASK_EVENTS, TaskContext, TaskEvent, TaskId, TaskInfo,
    TaskManager, TaskSpec, TaskState,
};
