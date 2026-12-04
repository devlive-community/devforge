//! Strongly typed identifiers.
//!
//! Numeric ids are dense indexes handed out by their owning table (files, projects, modules).
//! They are `Copy` and cheap to hash. [`PluginId`] is the reverse-DNS identity of a plugin.

use std::borrow::Borrow;
use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::{Error, Result};

/// Declares a `Copy` newtype id over an unsigned integer.
#[macro_export]
macro_rules! define_id {
    ($(#[$meta:meta])* $vis:vis struct $name:ident($repr:ty);) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, ::serde::Serialize, ::serde::Deserialize)]
        #[serde(transparent)]
        $vis struct $name($repr);

        impl $name {
            pub const fn new(raw: $repr) -> Self {
                Self(raw)
            }

            pub const fn raw(self) -> $repr {
                self.0
            }

            /// The id as a vector index.
            pub const fn index(self) -> usize {
                self.0 as usize
            }
        }

        impl ::std::fmt::Debug for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                write!(f, "{}({})", stringify!($name), self.0)
            }
        }

        impl ::std::fmt::Display for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                write!(f, "{}", self.0)
            }
        }
    };
}

define_id! {
    /// A file known to the virtual file system.
    pub struct FileId(u32);
}

define_id! {
    /// An open project.
    pub struct ProjectId(u32);
}

define_id! {
    /// A module inside a project.
    pub struct ModuleId(u32);
}

/// Reverse-DNS plugin identity, e.g. `org.devlive.devforge.maven`.
///
/// At least two segments separated by `.`; each segment starts with a lowercase letter or digit
/// and continues with lowercase letters, digits or `-`.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PluginId(Arc<str>);

impl PluginId {
    /// Identity of the platform itself, which declares the core extension points.
    pub const PLATFORM: &'static str = "org.devlive.devforge.platform";

    pub fn parse(text: &str) -> Result<Self> {
        if is_valid_plugin_id(text) {
            Ok(Self(Arc::from(text)))
        } else {
            Err(Error::new("plugin.id.invalid").with("id", text))
        }
    }

    pub fn platform() -> Self {
        Self(Arc::from(Self::PLATFORM))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn is_valid_plugin_id(text: &str) -> bool {
    let mut segments = 0;
    for segment in text.split('.') {
        segments += 1;
        let mut bytes = segment.bytes();
        let Some(first) = bytes.next() else {
            return false;
        };
        let lower_alnum = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
        if !lower_alnum(first) || !bytes.all(|byte| lower_alnum(byte) || byte == b'-') {
            return false;
        }
    }
    segments >= 2
}

impl fmt::Display for PluginId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for PluginId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PluginId({})", self.0)
    }
}

impl AsRef<str> for PluginId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl Borrow<str> for PluginId {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl Serialize for PluginId {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for PluginId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
#[path = "id_test.rs"]
mod tests;
