//! Resumable HTTP downloads with checksum verification.
//!
//! JDKs, build tools and language servers are large and come over unreliable networks. A
//! download writes to `<dest>.part` next to its destination and keeps the response's validator
//! (`ETag` or `Last-Modified`) in `<dest>.part.json`, so a later attempt — after a dropped
//! connection, a cancel or a restart — asks only for the missing bytes (`Range` with `If-Range`).
//! When the file is complete its checksum is compared with the expected one; only a verified
//! file is renamed to the destination. Failures are error codes with parameters, never text.

//!
//! Where a download comes from is configurable: mirror rules rewrite URL prefixes (tried before
//! the original address, or instead of it), and connections may go through a proxy and trust
//! extra certificate authorities.

mod checksum;
mod downloader;
mod mirrors;
mod network;
mod public;
mod sse;

pub use checksum::{Algorithm, Checksum, Hasher};
pub use downloader::{
    DownloadConfig, DownloadRequest, Downloaded, Downloader, Fetched, HttpRequest, HttpResponse,
    Probe, Progress, StreamHead, Streamed,
};
pub use mirrors::{MirrorPreset, MirrorRule, Mirrors, Source, presets};
pub use network::{NetworkConfig, ProxyConfig, bypasses};
pub use public::is_public;
pub use sse::{SseEvent, SseParser};
