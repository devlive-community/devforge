//! Downloading packages through the official repository's download service (ForgeStats).
//!
//! The repository's signed metadata says what a package is; the service says where to get it,
//! counts the download, and gives the packages of a paid edition only to its licenses:
//!
//! 1. `GET <base>/plugins/<id>/versions/<version>/download?source=<edition>` with an
//!    `Idempotency-Key` and, for a paid edition, `Authorization: Bearer <license key>`. It
//!    answers `302` with the address in `Location` and a receipt.
//! 2. The package is read from that address, without the license key.
//! 3. Once the package was checked, `POST <base>/downloads/<attempt>/complete` with the receipt
//!    counts it.
//!
//! A refusal is told apart by the service's own code (`license_expired`, …).

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use devforge_base::{Error, Result};
use devforge_download::{Downloader, HttpRequest, HttpResponse};
use devforge_plugin_manifest::Edition;
use devforge_plugin_repository::Offer;
use sha2::{Digest, Sha256};

/// The most bytes read of an answer that is no package.
const ANSWER: u64 = 64 * 1024;
/// How long to wait before asking again after a network error, a busy or a failing service.
const WAITS: &[Duration] = &[
    Duration::from_secs(1),
    Duration::from_secs(4),
    Duration::from_secs(10),
];

/// What proves a download, to count it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    attempt: String,
    token: String,
}

/// The download service at `base`, such as `https://forgestats.example.org/v1/apps/devforge`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    base: String,
    waits: &'static [Duration],
}

/// The edition as the service names its sources.
pub fn source(edition: Edition) -> &'static str {
    match edition {
        Edition::Community => "community",
        Edition::Ultimate => "ultimate",
    }
}

fn attempt_id(offer: &Offer) -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let seed = format!(
        "{}-{}-{:?}-{}",
        offer.path,
        std::process::id(),
        std::time::SystemTime::now(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    format!("{:x}", Sha256::digest(seed.as_bytes()))[..32].to_string()
}

fn header<'a>(response: &'a HttpResponse, name: &str) -> Option<&'a str> {
    response
        .headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

/// The code the service gave for refusing, if its answer has one.
fn problem(response: &HttpResponse) -> String {
    serde_json::from_slice::<serde_json::Value>(&response.body)
        .ok()
        .and_then(|body| Some(body.get("error")?.as_str()?.to_string()))
        .unwrap_or_default()
}

fn refused(response: &HttpResponse, offer: &Offer, url: &str) -> Error {
    let problem = problem(response);
    let code = match (response.status, problem.as_str()) {
        (401, _) => "marketplace.license.required",
        (403, "license_expired") => "marketplace.license.expired",
        (403, "license_revoked") => "marketplace.license.revoked",
        (403, "license_machine_removed") => "marketplace.license.machine-removed",
        (403, "license_other_edition") => "marketplace.license.other-edition",
        // Signed by nobody the service knows: a key handed out by hand.
        (403, _) => "marketplace.license.untrusted",
        (404 | 410, _) => "marketplace.package-withdrawn",
        (429, _) => "marketplace.busy",
        (503, "licensing_unavailable" | "source_unavailable") => "marketplace.service-unavailable",
        (status, _) => {
            return Error::new("download.http-status")
                .with("status", status.to_string())
                .with("url", url);
        }
    };
    Error::new(code).with("plugin", offer.manifest.id().as_str())
}

impl Service {
    pub fn new(base: &str) -> Self {
        Self {
            base: base.trim().trim_end_matches('/').to_string(),
            waits: WAITS,
        }
    }

    #[cfg(test)]
    pub(crate) fn hasty(base: &str) -> Self {
        Self {
            waits: &[Duration::ZERO],
            ..Self::new(base)
        }
    }

    /// Sends `request`, again after a while when the network failed or the service was busy.
    fn send(
        &self,
        downloader: &Downloader,
        request: &HttpRequest,
        limit: u64,
    ) -> Result<HttpResponse> {
        for wait in self.waits {
            match downloader.send(request, limit) {
                Ok(response)
                    if (response.status == 429 || response.status >= 500)
                        && !problem(&response).ends_with("_unavailable") => {}
                Err(error) if error.code() == "download.network" => {}
                answer => return answer,
            }
            std::thread::sleep(*wait);
        }
        downloader.send(request, limit)
    }

    /// The package of `offer`, not checked yet, and the receipt of its download. `key` is the
    /// license key held, sent only for a paid edition and only to the service.
    pub fn download(
        &self,
        downloader: &Downloader,
        offer: &Offer,
        key: Option<&str>,
    ) -> Result<(Vec<u8>, Option<Receipt>)> {
        let edition = offer.manifest.plugin.edition;
        let mut headers = vec![("Idempotency-Key".to_string(), attempt_id(offer))];
        if edition != Edition::Community {
            let key = key.ok_or_else(|| {
                Error::new("marketplace.license.required")
                    .with("plugin", offer.manifest.id().as_str())
            })?;
            headers.push((
                "Authorization".to_string(),
                format!("Bearer {}", key.trim()),
            ));
        }
        let url = format!(
            "{}/plugins/{}/versions/{}/download?source={}",
            self.base,
            offer.manifest.id(),
            offer.version(),
            source(edition)
        );
        let request = HttpRequest {
            method: "GET".to_string(),
            url: url.clone(),
            headers,
            keep_redirects: true,
            ..Default::default()
        };
        let answer = self.send(downloader, &request, ANSWER)?;
        if answer.status != 302 {
            return Err(refused(&answer, offer, &url));
        }
        let place = header(&answer, "location")
            .filter(|place| place.starts_with("https://") || place.starts_with("http://"))
            .ok_or_else(|| {
                Error::new("marketplace.service-unavailable")
                    .with("plugin", offer.manifest.id().as_str())
            })?
            .to_string();
        let receipt = header(&answer, "x-forge-attempt-id")
            .zip(header(&answer, "x-forge-receipt"))
            .map(|(attempt, token)| Receipt {
                attempt: attempt.to_string(),
                token: token.to_string(),
            });
        let request = HttpRequest {
            method: "GET".to_string(),
            url: place.clone(),
            ..Default::default()
        };
        let package = self.send(downloader, &request, offer.length)?;
        if !(200..=299).contains(&package.status) {
            // The address is signed: what follows the path is nobody's business.
            let place = place.split('?').next().unwrap_or_default().to_string();
            return Err(Error::new("download.http-status")
                .with("status", package.status.to_string())
                .with("url", place));
        }
        Ok((package.body, receipt))
    }

    /// Tells the service that the download of `receipt` arrived whole.
    pub fn complete(
        &self,
        downloader: &Downloader,
        receipt: &Receipt,
        sha256: &str,
        size: u64,
    ) -> Result<()> {
        let url = format!("{}/downloads/{}/complete", self.base, receipt.attempt);
        let body = serde_json::json!({ "sha256": sha256, "size": size });
        let request = HttpRequest {
            method: "POST".to_string(),
            url: url.clone(),
            headers: vec![
                (
                    "Authorization".to_string(),
                    format!("Bearer {}", receipt.token),
                ),
                ("Content-Type".to_string(), "application/json".to_string()),
            ],
            body: Some(body.to_string().into_bytes()),
            ..Default::default()
        };
        let answer = self.send(downloader, &request, ANSWER)?;
        if (200..=299).contains(&answer.status) {
            return Ok(());
        }
        Err(Error::new("download.http-status")
            .with("status", answer.status.to_string())
            .with("url", url))
    }
}

#[cfg(test)]
#[path = "marketplace_service_test.rs"]
pub(crate) mod tests;
