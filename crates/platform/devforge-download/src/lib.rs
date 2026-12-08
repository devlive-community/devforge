//! Resumable HTTP downloads with checksum verification.
//!
//! JDKs, build tools and language servers are large and come over unreliable networks. A
//! download writes to `<dest>.part` next to its destination and keeps the response's validator
//! (`ETag` or `Last-Modified`) in `<dest>.part.json`, so a later attempt — after a dropped
//! connection, a cancel or a restart — asks only for the missing bytes (`Range` with `If-Range`).
//! When the file is complete its checksum is compared with the expected one; only a verified
//! file is renamed to the destination. Failures are error codes with parameters, never text.

mod checksum;
mod downloader;

pub use checksum::{Algorithm, Checksum, Hasher};
pub use downloader::{DownloadConfig, DownloadRequest, Downloaded, Downloader, Progress};
