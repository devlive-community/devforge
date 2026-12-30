//! Projects on other computers: the core runs there, in `devforge-server`, and the window is
//! here. What reaches the other computer (`ssh`, say) is a plugin's to know; it names the
//! program to run, and the two ends talk over that program's input and output.

#[cfg(any(test, feature = "shell", feature = "headless"))]
pub mod client;
pub mod link;
pub mod server;
mod visit;

use serde::Deserialize;

/// How `devforge-server` on another computer is run from here.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Reach {
    /// What the computer is called, for the window's title.
    pub title: String,
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
}
