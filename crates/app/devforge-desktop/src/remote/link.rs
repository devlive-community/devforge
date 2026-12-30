//! What a window here and a core on another computer say to each other, over the input and output
//! of the program that reaches it (`ssh host devforge-server …`): no port is opened and no
//! secret is needed beyond that program's own sign-in.
//!
//! A frame is its kind (one byte), its length (four, big-endian) and its content. A window has a
//! program of its own; the core there ends with it.

use std::io::{Read, Write};

use devforge_base::{Error, Result};
use serde::{Deserialize, Serialize};

use crate::projects::ProjectInfo;

/// What both ends have to agree on.
pub const VERSION: u32 = 2;
/// The most a frame may hold. More is not a frame but something else on the line.
const MOST: u32 = 256 * 1024 * 1024;
/// Before the first frame: what a login prints comes first, and is skipped.
pub const MARK: &[u8] = b"\n#devforge-link#\n";

/// The kinds of frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The first of each end: [`Hello`] from there, [`Start`] from the window; then [`Ready`]
    /// from there.
    Greeting = 1,
    /// The page starts a session, instead of the one it had.
    Connect = 2,
    /// One message of the DevForge Protocol, either way.
    Message = 3,
    /// Bulk bytes for the page.
    Bytes = 4,
    /// The page wants a plugin's file: a [`FileAsked`]; and the answer, a [`FileHead`] in a line
    /// and the content after it.
    File = 5,
    /// The core wants something of the computer the window is on: an [`Errand`].
    Errand = 6,
    /// The main menu, for a system with a menu bar; and the action chosen in it, by its id.
    Menu = 7,
    /// A sign-in in the user's browser: a [`Visit`](super::visit::Visit) from the window, an
    /// [`Answer`](super::visit::Answer) from there.
    Visit = 8,
}

impl Kind {
    fn of(byte: u8) -> Option<Self> {
        [
            Self::Greeting,
            Self::Connect,
            Self::Message,
            Self::Bytes,
            Self::File,
            Self::Errand,
            Self::Menu,
            Self::Visit,
        ]
        .into_iter()
        .find(|kind| *kind as u8 == byte)
    }
}

/// The first words from there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub link: u32,
    /// The version of the IDE there. The page here has to be of the same.
    pub version: String,
}

/// The window's first words.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Start {
    /// The project's folder there; one starting with `~/` is in the user's home.
    pub path: String,
    /// The system here, whose shortcuts the user knows.
    pub os: String,
    pub locale: String,
    /// The user's settings and shortcuts here, for a computer that has none yet.
    pub settings: Option<String>,
    pub keymap: Option<String>,
}

/// The project is open there, or why it is not.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Ready {
    Project(ProjectInfo),
    Failed(Error),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileAsked {
    pub id: u64,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileHead {
    pub id: u64,
    /// None for a file that is not there.
    pub mime: Option<String>,
    pub policy: Option<String>,
}

/// What only the computer with the window can do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "do")]
pub enum Errand {
    OpenUrl {
        url: String,
    },
    /// Opens `url`, where the user signs in, once the window waits at `port` of its computer for
    /// the browser to come back.
    SignIn {
        url: String,
        port: u16,
    },
    Notify {
        title: String,
        body: String,
    },
    /// Another project there, in a window of its own.
    OpenProject {
        path: String,
    },
    CloseWindow,
    Quit,
    /// The size of the interface of every window.
    Zoom {
        zoom: crate::zoom::Zoom,
    },
}

fn broken(reason: impl ToString) -> Error {
    Error::new("remote.link").with("reason", reason.to_string())
}

pub fn write(to: &mut impl Write, kind: Kind, content: &[u8]) -> Result<()> {
    let length = u32::try_from(content.len())
        .ok()
        .filter(|length| *length <= MOST)
        .ok_or_else(|| broken("too long"))?;
    let mut head = [kind as u8, 0, 0, 0, 0];
    head[1..].copy_from_slice(&length.to_be_bytes());
    to.write_all(&head)
        .and_then(|()| to.write_all(content))
        .and_then(|()| to.flush())
        .map_err(broken)
}

pub fn write_json(to: &mut impl Write, kind: Kind, content: &impl Serialize) -> Result<()> {
    write(to, kind, &serde_json::to_vec(content).map_err(broken)?)
}

/// The next frame; none at the end.
pub fn read(from: &mut impl Read) -> Result<Option<(Kind, Vec<u8>)>> {
    let mut head = [0; 5];
    match from.read(&mut head[..1]) {
        Ok(0) => return Ok(None),
        Ok(_) => {}
        Err(e) => return Err(broken(e)),
    }
    from.read_exact(&mut head[1..]).map_err(broken)?;
    let length = u32::from_be_bytes([head[1], head[2], head[3], head[4]]);
    let kind = Kind::of(head[0]).filter(|_| length <= MOST);
    let kind = kind.ok_or_else(|| broken("not a frame"))?;
    let mut content = Vec::new();
    // Grows with what comes, not with what was announced.
    let read = from
        .take(u64::from(length))
        .read_to_end(&mut content)
        .map_err(broken)?;
    if read < length as usize {
        return Err(broken("cut off"));
    }
    Ok(Some((kind, content)))
}

pub fn parse<T: serde::de::DeserializeOwned>(content: &[u8]) -> Result<T> {
    serde_json::from_slice(content).map_err(broken)
}

/// Reads up to and with [`MARK`]; gives what came instead when there is none.
pub fn skip_to_mark(from: &mut impl Read) -> std::result::Result<(), String> {
    let mut before = Vec::new();
    let mut byte = [0];
    while before.len() < 64 * 1024 {
        match from.read(&mut byte) {
            Ok(1) => before.push(byte[0]),
            _ => break,
        }
        if before.ends_with(MARK) {
            return Ok(());
        }
    }
    Err(String::from_utf8_lossy(&before).trim().to_string())
}

/// A file's answer: its head in a line, then its content.
pub fn file_frame(head: &FileHead, content: &[u8]) -> Result<Vec<u8>> {
    let mut frame = serde_json::to_vec(head).map_err(broken)?;
    frame.push(b'\n');
    frame.extend_from_slice(content);
    Ok(frame)
}

pub fn split_file(frame: &[u8]) -> Result<(FileHead, &[u8])> {
    let at = frame
        .iter()
        .position(|byte| *byte == b'\n')
        .ok_or_else(|| broken("not a file"))?;
    Ok((parse(&frame[..at])?, &frame[at + 1..]))
}

#[cfg(test)]
#[path = "link_test.rs"]
mod tests;
