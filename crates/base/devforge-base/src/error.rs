//! Error model: a stable code plus typed parameters, never human text.
//!
//! Codes are lowercase dotted paths such as `plugin.resolve.conflict`. Each segment uses
//! `a-z`, `0-9` and `-`. The frontend maps every code to a translated message and fills in the
//! parameters, so codes must stay stable once released.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

/// Result alias used across DevForge crates.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// A parameter value attached to an [`Error`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ParamValue {
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
    List(Vec<ParamValue>),
}

impl fmt::Display for ParamValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bool(value) => write!(f, "{value}"),
            Self::Int(value) => write!(f, "{value}"),
            Self::Float(value) => write!(f, "{value}"),
            Self::Text(value) => write!(f, "{value:?}"),
            Self::List(values) => {
                f.write_str("[")?;
                for (index, value) in values.iter().enumerate() {
                    if index > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{value}")?;
                }
                f.write_str("]")
            }
        }
    }
}

macro_rules! impl_param_from {
    ($($ty:ty => $variant:ident via $conv:expr),* $(,)?) => {
        $(impl From<$ty> for ParamValue {
            fn from(value: $ty) -> Self {
                Self::$variant($conv(value))
            }
        })*
    };
}

impl_param_from! {
    bool => Bool via std::convert::identity,
    i32 => Int via i64::from,
    i64 => Int via std::convert::identity,
    u32 => Int via i64::from,
    f64 => Float via std::convert::identity,
    String => Text via std::convert::identity,
    &str => Text via str::to_owned,
}

impl From<u64> for ParamValue {
    /// Values beyond `i64::MAX` are clamped; they only occur in diagnostics.
    fn from(value: u64) -> Self {
        Self::Int(i64::try_from(value).unwrap_or(i64::MAX))
    }
}

impl From<usize> for ParamValue {
    fn from(value: usize) -> Self {
        Self::Int(i64::try_from(value).unwrap_or(i64::MAX))
    }
}

impl<T: Into<ParamValue>> From<Vec<T>> for ParamValue {
    fn from(values: Vec<T>) -> Self {
        Self::List(values.into_iter().map(Into::into).collect())
    }
}

/// A failure described by a stable code and parameters.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Error {
    code: Cow<'static, str>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    params: BTreeMap<String, ParamValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cause: Option<Box<Error>>,
}

impl Error {
    /// Code reported when an operation observed a cancellation request.
    pub const CANCELLED: &'static str = "cancelled";

    /// Creates an error with a static code.
    ///
    /// Invalid codes are a programming error: they panic in debug builds and are kept as-is in
    /// release builds so the failure is still reported.
    pub fn new(code: &'static str) -> Self {
        debug_assert!(is_valid_code(code), "invalid error code `{code}`");
        Self {
            code: Cow::Borrowed(code),
            params: BTreeMap::new(),
            cause: None,
        }
    }

    /// Creates an error whose code is computed at runtime, for example from a plugin.
    /// Returns `None` when the code does not follow the code syntax.
    pub fn dynamic(code: impl Into<String>) -> Option<Self> {
        let code = code.into();
        is_valid_code(&code).then(|| Self {
            code: Cow::Owned(code),
            params: BTreeMap::new(),
            cause: None,
        })
    }

    /// The error reported for a cancelled operation.
    pub fn cancelled() -> Self {
        Self::new(Self::CANCELLED)
    }

    /// Adds or replaces a parameter.
    #[must_use]
    pub fn with(mut self, name: impl Into<String>, value: impl Into<ParamValue>) -> Self {
        self.params.insert(name.into(), value.into());
        self
    }

    /// Records the error that led to this one.
    #[must_use]
    pub fn caused_by(mut self, cause: Error) -> Self {
        self.cause = Some(Box::new(cause));
        self
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn params(&self) -> &BTreeMap<String, ParamValue> {
        &self.params
    }

    pub fn param(&self, name: &str) -> Option<&ParamValue> {
        self.params.get(name)
    }

    pub fn cause(&self) -> Option<&Error> {
        self.cause.as_deref()
    }

    pub fn is_cancelled(&self) -> bool {
        self.code == Self::CANCELLED
    }
}

/// Returns true when `code` is a valid error code (`segment(.segment)*`, see module docs).
pub fn is_valid_code(code: &str) -> bool {
    !code.is_empty()
        && code.split('.').all(|segment| {
            !segment.is_empty()
                && !segment.starts_with('-')
                && !segment.ends_with('-')
                && segment
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        })
}

/// Developer-facing rendering for logs, e.g. `vfs.not-found {path="a.txt"}`.
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.code)?;
        if !self.params.is_empty() {
            f.write_str(" {")?;
            for (index, (name, value)) in self.params.iter().enumerate() {
                if index > 0 {
                    f.write_str(", ")?;
                }
                write!(f, "{name}={value}")?;
            }
            f.write_str("}")?;
        }
        if let Some(cause) = &self.cause {
            write!(f, ": {cause}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.cause
            .as_deref()
            .map(|cause| cause as &(dyn std::error::Error + 'static))
    }
}

#[cfg(test)]
#[path = "error_test.rs"]
mod tests;
