//! Expected digests and their verification.

use std::fmt::Write as _;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use devforge_base::{Error, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256, Sha512};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Algorithm {
    Sha256,
    Sha512,
}

impl Algorithm {
    pub fn name(self) -> &'static str {
        match self {
            Self::Sha256 => "sha256",
            Self::Sha512 => "sha512",
        }
    }

    fn hex_len(self) -> usize {
        match self {
            Self::Sha256 => 64,
            Self::Sha512 => 128,
        }
    }
}

/// A digest the downloaded file must have.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checksum {
    pub algorithm: Algorithm,
    /// Lowercase hex.
    pub hex: String,
}

impl Checksum {
    /// Parses `hex` (any case, surrounding space ignored) for `algorithm`.
    pub fn new(algorithm: Algorithm, hex: &str) -> Result<Self> {
        let hex = hex.trim().to_ascii_lowercase();
        if hex.len() != algorithm.hex_len() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::new("download.checksum-invalid")
                .with("algorithm", algorithm.name())
                .with("checksum", hex));
        }
        Ok(Self { algorithm, hex })
    }

    /// Parses a checksum file as published next to downloads (`<hex>` or `<hex>  <file name>`).
    pub fn from_file_text(algorithm: Algorithm, text: &str) -> Result<Self> {
        let hex = text.split_whitespace().next().unwrap_or_default();
        Self::new(algorithm, hex)
    }

    /// Hashes the file at `path` and compares.
    pub fn verify_file(&self, path: &Path) -> Result<()> {
        let mut hasher = Hasher::new(self.algorithm);
        let mut file = File::open(path).map_err(|e| io_error(&e, path))?;
        let mut buffer = vec![0; 64 * 1024];
        loop {
            let read = file.read(&mut buffer).map_err(|e| io_error(&e, path))?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
        let actual = hasher.finish();
        if actual == self.hex {
            Ok(())
        } else {
            Err(Error::new("download.checksum-mismatch")
                .with("algorithm", self.algorithm.name())
                .with("expected", self.hex.clone())
                .with("actual", actual))
        }
    }
}

/// A running digest.
#[derive(Debug)]
pub enum Hasher {
    Sha256(Sha256),
    Sha512(Sha512),
}

impl Hasher {
    pub fn new(algorithm: Algorithm) -> Self {
        match algorithm {
            Algorithm::Sha256 => Self::Sha256(Sha256::new()),
            Algorithm::Sha512 => Self::Sha512(Sha512::new()),
        }
    }

    pub fn update(&mut self, bytes: &[u8]) {
        match self {
            Self::Sha256(h) => h.update(bytes),
            Self::Sha512(h) => h.update(bytes),
        }
    }

    /// The digest in lowercase hex.
    pub fn finish(self) -> String {
        let bytes = match self {
            Self::Sha256(h) => h.finalize().to_vec(),
            Self::Sha512(h) => h.finalize().to_vec(),
        };
        bytes.iter().fold(String::new(), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
    }
}

pub(crate) fn io_error(error: &std::io::Error, path: &Path) -> Error {
    Error::new("download.io")
        .with("path", path.display().to_string())
        .with("reason", error.kind().to_string())
}

#[cfg(test)]
#[path = "checksum_test.rs"]
mod tests;
