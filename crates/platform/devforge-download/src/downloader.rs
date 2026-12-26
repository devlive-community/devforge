//! The downloader: one file over HTTP, resumed across attempts and verified at the end.

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use devforge_base::{CancellationToken, Error, Result};
use serde::{Deserialize, Serialize};

use crate::checksum::{Checksum, io_error};
use crate::mirrors::Mirrors;
use crate::network::{Agents, NetworkConfig, Timeouts, bypasses};
use crate::public::{is_refusal, led_to, refused};

/// How often progress is reported at most.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);
const CHUNK: usize = 64 * 1024;

#[derive(Debug, Clone)]
pub struct DownloadConfig {
    pub user_agent: String,
    pub connect_timeout: Duration,
    /// How long to wait for the response headers.
    pub response_timeout: Duration,
    /// Attempts in all, the first included; each later one resumes.
    pub attempts: u32,
    /// The pause before the second attempt; it doubles for each further one.
    pub retry_delay: Duration,
    /// Bytes per second, if limited.
    pub rate_limit: Option<u64>,
    pub network: NetworkConfig,
    pub mirrors: Mirrors,
}

impl Default for DownloadConfig {
    fn default() -> Self {
        Self {
            user_agent: concat!("DevForge/", env!("CARGO_PKG_VERSION")).to_string(),
            connect_timeout: Duration::from_secs(20),
            response_timeout: Duration::from_secs(60),
            attempts: 4,
            retry_delay: Duration::from_secs(1),
            rate_limit: None,
            network: NetworkConfig::default(),
            mirrors: Mirrors::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadRequest {
    pub url: String,
    /// Where the verified file ends up.
    pub dest: PathBuf,
    pub checksum: Option<Checksum>,
    /// The expected size, when the catalog knows it.
    pub size: Option<u64>,
}

impl DownloadRequest {
    pub fn new(url: impl Into<String>, dest: impl Into<PathBuf>) -> Self {
        Self {
            url: url.into(),
            dest: dest.into(),
            checksum: None,
            size: None,
        }
    }

    #[must_use]
    pub fn checksum(mut self, checksum: Checksum) -> Self {
        self.checksum = Some(checksum);
        self
    }

    #[must_use]
    pub fn size(mut self, size: u64) -> Self {
        self.size = Some(size);
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    /// Bytes on disk so far, earlier attempts included.
    pub downloaded: u64,
    /// The full size, once known.
    pub total: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Downloaded {
    pub path: PathBuf,
    pub size: u64,
    /// Bytes that were already on disk from an earlier attempt or run.
    pub resumed_from: u64,
    /// Whether the destination was already there and verified, so nothing was fetched.
    pub cached: bool,
    /// Where it came from (a mirror's address when one served it).
    pub url: String,
    pub mirror: bool,
}

/// What a [`Downloader::probe`] found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Probe {
    pub status: u16,
    pub millis: u64,
    /// The proxy it went through (`host:port`), if any.
    pub proxy: Option<String>,
}

/// A small response read whole (see [`Downloader::read_small`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fetched {
    pub status: u16,
    pub content_type: Option<String>,
    pub body: Vec<u8>,
}

/// How often a sent request is led elsewhere at most.
const MAX_REDIRECTS: u32 = 10;

/// A request to send as it is (see [`Downloader::send`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    /// Whether an answer that leads elsewhere is answered as it is rather than followed.
    pub keep_redirects: bool,
}

/// The status and headers of a streamed answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamHead {
    pub status: u16,
    pub reason: String,
    /// In the order received, names lowercase.
    pub headers: Vec<(String, String)>,
}

/// How a streamed answer ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Streamed {
    /// Body bytes read.
    pub bytes: u64,
    /// From sending to the last byte read.
    pub elapsed: Duration,
    /// Whether reading stopped because it was cancelled.
    pub cancelled: bool,
}

/// What the server answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    /// The status's usual phrase, such as `Not Found`; empty for one unknown.
    pub reason: String,
    /// In the order received, names lowercase.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// Whether the body went on past the limit.
    pub truncated: bool,
    /// From sending to the last byte read.
    pub elapsed: Duration,
}

/// What `<dest>.part.json` keeps about the partial file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct PartState {
    url: String,
    /// `ETag` (strong only) or `Last-Modified`, for `If-Range`.
    validator: Option<String>,
    total: Option<u64>,
}

#[derive(Debug)]
pub struct Downloader {
    agents: Agents,
    config: DownloadConfig,
}

impl Downloader {
    /// A downloader for `config`; fails when the proxy or a certificate file is invalid.
    pub fn new(config: DownloadConfig) -> Result<Self> {
        let agents = Agents::new(
            &config.network,
            &Timeouts {
                user_agent: config.user_agent.clone(),
                connect: config.connect_timeout,
                response: config.response_timeout,
            },
        )?;
        Ok(Self { agents, config })
    }

    /// Where a download into `dest` keeps its bytes until it is verified.
    pub fn part_path(dest: &Path) -> PathBuf {
        suffixed(dest, ".part")
    }

    fn state_path(dest: &Path) -> PathBuf {
        suffixed(dest, ".part.json")
    }

    /// Throws away what a download into `dest` has so far.
    pub fn discard(dest: &Path) {
        let _ = fs::remove_file(Self::part_path(dest));
        let _ = fs::remove_file(Self::state_path(dest));
    }

    /// Downloads `request`, resuming what an earlier attempt left. A cancel keeps the partial
    /// file for later; a checksum or size mismatch throws it away. Mirrors are tried first;
    /// when one fails the next source is tried.
    pub fn download(
        &self,
        request: &DownloadRequest,
        cancel: &CancellationToken,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<Downloaded> {
        // Two at once would write the same partial file; the second finds what the first got.
        let _turn = Turn::take(&request.dest, cancel)?;
        if let Some(cached) = self.cached(request) {
            return Ok(cached);
        }
        if let Some(parent) = request.dest.parent() {
            fs::create_dir_all(parent).map_err(|e| io_error(&e, parent))?;
        }
        let sources = self
            .config
            .mirrors
            .sources(&request.url, request.checksum.is_some())?;
        let mut failure = None;
        for source in sources {
            let from = DownloadRequest {
                url: source.url.clone(),
                ..request.clone()
            };
            match self.fetch(&from, cancel, progress) {
                Ok(mut done) => {
                    done.mirror = source.mirror;
                    return Ok(done);
                }
                Err(error) if error.is_cancelled() => return Err(error),
                Err(error) => {
                    tracing::info!(code = error.code(), %error, url = %source.url, proxy = ?self.agents.proxy_for(&source.url), "download source failed");
                    failure = Some(error);
                }
            }
        }
        Err(failure
            .unwrap_or_else(|| Error::new("download.no-mirror").with("url", request.url.as_str())))
    }

    /// Downloads `request` from its own address, retrying.
    fn fetch(
        &self,
        request: &DownloadRequest,
        cancel: &CancellationToken,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<Downloaded> {
        let part = Self::part_path(&request.dest);
        let resumed_from = file_len(&part);
        let mut attempt = 1;
        loop {
            cancel.check()?;
            match self.attempt(request, cancel, progress) {
                Ok(()) => break,
                Err(error) if attempt < self.config.attempts && retryable(&error) => {
                    tracing::info!(code = error.code(), %error, attempt, url = %request.url, "download attempt failed; retrying");
                    let pause = self.config.retry_delay * 2u32.saturating_pow(attempt - 1);
                    sleep_unless_cancelled(pause, cancel)?;
                    attempt += 1;
                }
                Err(error) => return Err(error),
            }
        }
        let size = file_len(&part);
        if let Some(expected) = request.size
            && size != expected
        {
            Self::discard(&request.dest);
            return Err(Error::new("download.size-mismatch")
                .with("url", request.url.as_str())
                .with("expected", expected)
                .with("actual", size));
        }
        if let Some(checksum) = &request.checksum
            && let Err(error) = checksum.verify_file(&part)
        {
            Self::discard(&request.dest);
            return Err(error.with("url", request.url.as_str()));
        }
        if request.dest.exists() {
            fs::remove_file(&request.dest).map_err(|e| io_error(&e, &request.dest))?;
        }
        fs::rename(&part, &request.dest).map_err(|e| io_error(&e, &request.dest))?;
        let _ = fs::remove_file(Self::state_path(&request.dest));
        Ok(Downloaded {
            path: request.dest.clone(),
            size,
            resumed_from,
            cached: false,
            url: request.url.clone(),
            mirror: false,
        })
    }

    /// Asks for the first byte of `url` the way a download would (proxy, certificates; no
    /// mirrors), to check the network settings.
    pub fn probe(&self, url: &str) -> Result<Probe> {
        let began = Instant::now();
        let response = self
            .agents
            .for_url(url)
            .get(url)
            .header("Range", "bytes=0-0")
            .call()
            .map_err(|e| network_error(url, &e))?;
        let status = response.status().as_u16();
        if status >= 400 {
            return Err(Error::new("download.http-status")
                .with("url", url)
                .with("status", u32::from(status)));
        }
        Ok(Probe {
            status,
            millis: u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX),
            proxy: self.agents.proxy_for(url),
        })
    }

    /// Reads `url` whole with the network settings (proxy, certificates), without mirrors:
    /// for small documents such as catalogs, not for files to keep. Errors: `download.network`,
    /// `download.http-status` (`url`, `status`) for 4xx/5xx, `download.too-large` (`url`,
    /// `limit`) past `limit` bytes, `download.io`.
    pub fn read_small(&self, url: &str, limit: u64) -> Result<Fetched> {
        // A dropped connection or a busy server is tried again, as downloads are.
        let mut attempt = 1;
        loop {
            match self.read_once(url, limit) {
                Err(error) if attempt < self.config.attempts && retryable(&error) => {
                    tracing::info!(code = error.code(), %error, attempt, url, "read failed; retrying");
                    std::thread::sleep(self.config.retry_delay * 2u32.saturating_pow(attempt - 1));
                    attempt += 1;
                }
                outcome => return outcome,
            }
        }
    }

    fn read_once(&self, url: &str, limit: u64) -> Result<Fetched> {
        let mut response = self
            .agents
            .for_url(url)
            .get(url)
            .call()
            .map_err(|e| network_error(url, &e))?;
        let status = response.status().as_u16();
        if status >= 400 {
            return Err(Error::new("download.http-status")
                .with("url", url)
                .with("status", u32::from(status)));
        }
        let content_type = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let mut body = Vec::new();
        response
            .body_mut()
            .as_reader()
            .take(limit.saturating_add(1))
            .read_to_end(&mut body)
            .map_err(|e| {
                Error::new("download.network")
                    .with("url", url)
                    .with("reason", e.kind().to_string())
            })?;
        if body.len() as u64 > limit {
            return Err(Error::new("download.too-large")
                .with("url", url)
                .with("limit", limit));
        }
        Ok(Fetched {
            status,
            content_type,
            body,
        })
    }

    /// Sends `request` as the user set the network up (proxy, certificate authorities; no
    /// mirrors, no retries) and answers whatever the server says, an error status included,
    /// with at most `limit` bytes of the body. Errors: `download.request-invalid` (`reason`),
    /// `download.network`.
    pub fn send(&self, request: &HttpRequest, limit: u64) -> Result<HttpResponse> {
        self.send_with(self.agents.for_url(&request.url), request, limit)
    }

    /// Reads `url`, which someone else than the user chose (a model, a page), whole: only from
    /// the public internet, wherever it leads, not from this computer, its network or a cloud's
    /// metadata. Hosts in `allowed` (as on a no-proxy list) are read whatever they are. Errors:
    /// those of [`Self::read_small`] and `download.address-private` (`url`).
    pub fn read_public(&self, url: &str, limit: u64, allowed: &[String]) -> Result<Fetched> {
        let mut url = url.to_string();
        for _ in 0..=MAX_REDIRECTS {
            let uri: ureq::http::Uri = url
                .parse()
                .map_err(|_| Error::new("download.url-invalid").with("url", url.as_str()))?;
            let agent = if bypasses(uri.host().unwrap_or_default(), allowed) {
                self.agents.for_url(&url)
            } else {
                self.agents.for_public(&uri)?
            };
            let request = HttpRequest {
                method: "GET".into(),
                url: url.clone(),
                keep_redirects: true,
                ..HttpRequest::default()
            };
            let answer = self.send_with(agent, &request, limit)?;
            let header = |name: &str| {
                let found = answer.headers.iter().find(|(known, _)| known == name);
                found.map(|(_, value)| value.clone())
            };
            if matches!(answer.status, 301 | 302 | 303 | 307 | 308)
                && let Some(location) = header("location")
            {
                url = led_to(&uri, &location)
                    .ok_or_else(|| Error::new("download.url-invalid").with("url", location))?;
                continue;
            }
            if answer.status >= 400 {
                return Err(Error::new("download.http-status")
                    .with("url", url)
                    .with("status", u32::from(answer.status)));
            }
            if answer.truncated {
                return Err(Error::new("download.too-large")
                    .with("url", url)
                    .with("limit", limit));
            }
            return Ok(Fetched {
                status: answer.status,
                content_type: header("content-type"),
                body: answer.body,
            });
        }
        Err(Error::new("download.network")
            .with("url", url)
            .with("reason", "too-many-redirects"))
    }

    fn send_with(
        &self,
        agent: &ureq::Agent,
        request: &HttpRequest,
        limit: u64,
    ) -> Result<HttpResponse> {
        let invalid =
            |reason: String| Error::new("download.request-invalid").with("reason", reason);
        let mut builder = ureq::http::Request::builder()
            .method(request.method.as_str())
            .uri(request.url.as_str());
        for (name, value) in &request.headers {
            builder = builder.header(name.as_str(), value.as_str());
        }
        let redirects = if request.keep_redirects {
            0
        } else {
            MAX_REDIRECTS
        };
        let started = Instant::now();
        let sent = match &request.body {
            Some(body) => builder
                .body(body.clone())
                .map_err(|e| invalid(e.to_string()))
                .and_then(|r| {
                    let r = agent.configure_request(r).max_redirects(redirects).build();
                    agent.run(r).map_err(|e| network_error(&request.url, &e))
                }),
            None => builder
                .body(())
                .map_err(|e| invalid(e.to_string()))
                .and_then(|r| {
                    let r = agent.configure_request(r).max_redirects(redirects).build();
                    agent.run(r).map_err(|e| network_error(&request.url, &e))
                }),
        };
        let mut response = sent?;
        let headers = response
            .headers()
            .iter()
            .map(|(name, value)| {
                (
                    name.to_string(),
                    String::from_utf8_lossy(value.as_bytes()).to_string(),
                )
            })
            .collect();
        let mut body = Vec::new();
        response
            .body_mut()
            .as_reader()
            .take(limit.saturating_add(1))
            .read_to_end(&mut body)
            .map_err(|e| {
                Error::new("download.network")
                    .with("url", request.url.as_str())
                    .with("reason", e.kind().to_string())
            })?;
        let truncated = body.len() as u64 > limit;
        body.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
        Ok(HttpResponse {
            status: response.status().as_u16(),
            reason: response
                .status()
                .canonical_reason()
                .unwrap_or_default()
                .to_string(),
            headers,
            body,
            truncated,
            elapsed: started.elapsed(),
        })
    }

    /// Sends `request` and hands its answer on as it arrives: `head` once with the status and
    /// headers, then `chunk` with each piece of the body as it is read. Reading stops when
    /// `token` is cancelled (between pieces), and fails once the body has taken longer than
    /// `limit`. Any status counts as an answer.
    pub fn stream(
        &self,
        request: &HttpRequest,
        limit: Duration,
        token: &CancellationToken,
        head: &mut dyn FnMut(&StreamHead),
        chunk: &mut dyn FnMut(&[u8]),
    ) -> Result<Streamed> {
        let invalid =
            |reason: String| Error::new("download.request-invalid").with("reason", reason);
        let mut builder = ureq::http::Request::builder()
            .method(request.method.as_str())
            .uri(request.url.as_str());
        for (name, value) in &request.headers {
            builder = builder.header(name.as_str(), value.as_str());
        }
        let agent = self.agents.for_url(&request.url);
        let started = Instant::now();
        let body = request.body.clone().unwrap_or_default();
        let built = builder.body(body).map_err(|e| invalid(e.to_string()))?;
        let built = agent
            .configure_request(built)
            .timeout_recv_body(Some(limit))
            .build();
        let mut response = agent
            .run(built)
            .map_err(|e| network_error(&request.url, &e))?;
        head(&StreamHead {
            status: response.status().as_u16(),
            reason: response
                .status()
                .canonical_reason()
                .unwrap_or_default()
                .to_string(),
            headers: response
                .headers()
                .iter()
                .map(|(name, value)| {
                    (
                        name.to_string(),
                        String::from_utf8_lossy(value.as_bytes()).to_string(),
                    )
                })
                .collect(),
        });
        let mut reader = response.body_mut().as_reader();
        let mut buffer = [0u8; 8192];
        let mut bytes = 0u64;
        loop {
            if token.is_cancelled() {
                return Ok(Streamed {
                    bytes,
                    elapsed: started.elapsed(),
                    cancelled: true,
                });
            }
            let read = match reader.read(&mut buffer) {
                Ok(read) => read,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    let timed_out = e.kind() == std::io::ErrorKind::TimedOut
                        || e.to_string().to_ascii_lowercase().contains("timeout");
                    return Err(Error::new("download.network")
                        .with("url", request.url.as_str())
                        .with(
                            "reason",
                            if timed_out {
                                "timeout".to_string()
                            } else {
                                e.kind().to_string()
                            },
                        ));
                }
            };
            if read == 0 {
                break;
            }
            bytes += read as u64;
            chunk(&buffer[..read]);
        }
        Ok(Streamed {
            bytes,
            elapsed: started.elapsed(),
            cancelled: false,
        })
    }

    /// The destination, when it is already there and matches the checksum.
    fn cached(&self, request: &DownloadRequest) -> Option<Downloaded> {
        let checksum = request.checksum.as_ref()?;
        if !request.dest.is_file() || checksum.verify_file(&request.dest).is_err() {
            return None;
        }
        let size = file_len(&request.dest);
        Some(Downloaded {
            path: request.dest.clone(),
            size,
            resumed_from: size,
            cached: true,
            url: request.url.clone(),
            mirror: false,
        })
    }

    /// One request: fetches what the partial file is missing.
    fn attempt(
        &self,
        request: &DownloadRequest,
        cancel: &CancellationToken,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<()> {
        let part = Self::part_path(&request.dest);
        let state_path = Self::state_path(&request.dest);
        let state = read_state(&state_path).filter(|s| s.url == request.url);
        let mut have = file_len(&part);
        let validator = state.as_ref().and_then(|s| s.validator.clone());
        if have > 0 && validator.is_none() {
            // Nothing tells whether the server's file is still the same: start over.
            have = 0;
        }
        let known_total = request.size.or(state.as_ref().and_then(|s| s.total));
        if have > 0 && known_total == Some(have) {
            return Ok(());
        }
        if known_total.is_some_and(|total| have > total) {
            have = 0;
        }

        let mut call = self.agents.for_url(&request.url).get(&request.url);
        if have > 0
            && let Some(validator) = &validator
        {
            call = call
                .header("Range", format!("bytes={have}-"))
                .header("If-Range", validator.as_str());
        }
        let mut response = call.call().map_err(|e| network_error(&request.url, &e))?;
        let status = response.status().as_u16();
        let headers = response.headers();
        let header = |name: &str| {
            headers
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string)
        };
        let length = header("content-length").and_then(|v| v.trim().parse::<u64>().ok());
        let (start, total) = match status {
            206 => match header("content-range").as_deref().and_then(content_range) {
                Some((start, total)) if start == have => (have, total.or(known_total)),
                _ => {
                    // Not the range asked for: fetch it whole next time.
                    Self::discard(&request.dest);
                    return Err(
                        Error::new("download.range-rejected").with("url", request.url.as_str())
                    );
                }
            },
            200 => (0, length.or(request.size)),
            416 => {
                Self::discard(&request.dest);
                return Err(Error::new("download.range-rejected").with("url", request.url.as_str()));
            }
            _ => {
                return Err(Error::new("download.http-status")
                    .with("url", request.url.as_str())
                    .with("status", u32::from(status)));
            }
        };
        let validator = header("etag")
            .filter(|tag| !tag.starts_with("W/"))
            .or_else(|| header("last-modified"));
        let next = PartState {
            url: request.url.clone(),
            validator,
            total,
        };
        if state.as_ref() != Some(&next) {
            write_state(&state_path, &next)?;
        }

        let mut file = if start == 0 {
            File::create(&part)
        } else {
            OpenOptions::new().append(true).open(&part)
        }
        .map_err(|e| io_error(&e, &part))?;
        let mut downloaded = start;
        progress(Progress { downloaded, total });
        let mut reader = response.body_mut().as_reader();
        let mut buffer = vec![0; CHUNK];
        let began = Instant::now();
        let mut reported = Instant::now();
        let mut fetched: u64 = 0;
        loop {
            if cancel.is_cancelled() {
                let _ = file.flush();
                return Err(Error::cancelled());
            }
            let read = reader.read(&mut buffer).map_err(|e| {
                Error::new("download.network")
                    .with("url", request.url.as_str())
                    .with("reason", e.kind().to_string())
            })?;
            if read == 0 {
                break;
            }
            file.write_all(&buffer[..read])
                .map_err(|e| io_error(&e, &part))?;
            downloaded += read as u64;
            fetched += read as u64;
            if reported.elapsed() >= PROGRESS_EVERY {
                progress(Progress { downloaded, total });
                reported = Instant::now();
            }
            if let Some(rate) = self.config.rate_limit.filter(|r| *r > 0) {
                let due = Duration::from_secs_f64(fetched as f64 / rate as f64);
                if let Some(ahead) = due.checked_sub(began.elapsed()) {
                    thread::sleep(ahead);
                }
            }
        }
        file.sync_all().map_err(|e| io_error(&e, &part))?;
        progress(Progress { downloaded, total });
        if let Some(total) = total
            && downloaded < total
        {
            return Err(Error::new("download.incomplete")
                .with("url", request.url.as_str())
                .with("expected", total)
                .with("actual", downloaded));
        }
        Ok(())
    }
}

/// The files being downloaded in this process.
static BUSY: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
/// Told when one is no longer.
static DONE: Condvar = Condvar::new();
/// How often a download waiting for its turn looks whether it was cancelled.
const LOOK_EVERY: Duration = Duration::from_millis(100);

/// The right to download to a file, held by one download at a time.
struct Turn(PathBuf);

impl Turn {
    /// Waits until no other download writes to `dest`.
    fn take(dest: &Path, cancel: &CancellationToken) -> Result<Self> {
        let mut busy = BUSY.lock().unwrap_or_else(|p| p.into_inner());
        while busy.contains(dest) {
            cancel.check()?;
            busy = DONE
                .wait_timeout(busy, LOOK_EVERY)
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
        busy.insert(dest.to_path_buf());
        Ok(Self(dest.to_path_buf()))
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        BUSY.lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&self.0);
        DONE.notify_all();
    }
}

/// Whether another attempt may succeed.
fn retryable(error: &Error) -> bool {
    match error.code() {
        "download.network" | "download.incomplete" | "download.range-rejected" => true,
        "download.http-status" => matches!(
            error.param("status"),
            Some(devforge_base::ParamValue::Int(408 | 429 | 500..=599))
        ),
        _ => false,
    }
}

fn network_error(url: &str, error: &ureq::Error) -> Error {
    if is_refusal(error) {
        return refused(url);
    }
    let reason = match error {
        ureq::Error::Timeout(_) => "timeout".to_string(),
        ureq::Error::HostNotFound => "host-not-found".to_string(),
        ureq::Error::ConnectionFailed => "connection-failed".to_string(),
        ureq::Error::Io(e) => e.kind().to_string(),
        other => other.to_string(),
    };
    Error::new("download.network")
        .with("url", url)
        .with("reason", reason)
}

/// The start and total of `bytes <start>-<end>/<total|*>`.
pub(crate) fn content_range(value: &str) -> Option<(u64, Option<u64>)> {
    let rest = value.trim().strip_prefix("bytes")?.trim_start();
    let (range, total) = rest.split_once('/')?;
    let (start, _end) = range.split_once('-')?;
    let total = match total.trim() {
        "*" => None,
        total => Some(total.parse().ok()?),
    };
    Some((start.trim().parse().ok()?, total))
}

fn sleep_unless_cancelled(pause: Duration, cancel: &CancellationToken) -> Result<()> {
    let until = Instant::now() + pause;
    while Instant::now() < until {
        cancel.check()?;
        thread::sleep(Duration::from_millis(20).min(until - Instant::now()));
    }
    cancel.check()
}

fn suffixed(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

fn file_len(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |m| m.len())
}

fn read_state(path: &Path) -> Option<PartState> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

fn write_state(path: &Path, state: &PartState) -> Result<()> {
    let bytes = serde_json::to_vec(state).map_err(|_| Error::new("download.io"))?;
    fs::write(path, bytes).map_err(|e| io_error(&e, path))
}

#[cfg(test)]
#[path = "downloader_test.rs"]
mod tests;
