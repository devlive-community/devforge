//! How downloads reach the network: the proxy, hosts that bypass it, and which certificates
//! are trusted.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use devforge_base::{Error, Result};
use serde::{Deserialize, Serialize};
use ureq::tls::{Certificate, PemItem, RootCerts, TlsConfig, TlsProvider};
use ureq::unversioned::transport::DefaultConnector;

use crate::public::{PublicOnly, check_host, check_lookup};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "mode")]
pub enum ProxyConfig {
    /// Connect directly.
    #[default]
    None,
    /// `HTTPS_PROXY`, `HTTP_PROXY`, `ALL_PROXY` and `NO_PROXY` from the environment.
    Environment,
    /// `http://`, `https://`, `socks4://`, `socks4a://` or `socks5://`, optionally with
    /// `user:password@`.
    Manual { url: String, no_proxy: Vec<String> },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NetworkConfig {
    pub proxy: ProxyConfig,
    /// PEM files with extra certificate authorities (an organisation's TLS-inspecting proxy
    /// or internal repository). With none, the system's trust store decides.
    pub ca_files: Vec<PathBuf>,
}

/// The HTTP agents for a configuration: one through the proxy and one direct.
#[derive(Debug)]
pub(crate) struct Agents {
    direct: ureq::Agent,
    /// Direct, and only to addresses of the internet.
    public: ureq::Agent,
    proxied: Option<(ureq::Agent, ureq::Proxy, Vec<String>)>,
}

pub(crate) struct Timeouts {
    pub user_agent: String,
    pub connect: Duration,
    pub response: Duration,
}

impl Agents {
    pub(crate) fn new(network: &NetworkConfig, timeouts: &Timeouts) -> Result<Self> {
        let tls = tls_config(&network.ca_files)?;
        let agent = |proxy: Option<ureq::Proxy>| -> ureq::Agent {
            ureq::Agent::config_builder()
                .tls_config(tls.clone())
                .proxy(proxy)
                .http_status_as_error(false)
                .user_agent(timeouts.user_agent.as_str())
                .timeout_connect(Some(timeouts.connect))
                .timeout_recv_response(Some(timeouts.response))
                .build()
                .into()
        };
        let proxied = match &network.proxy {
            ProxyConfig::None => None,
            // ureq applies `NO_PROXY` itself for a proxy read from the environment.
            ProxyConfig::Environment => ureq::Proxy::try_from_env().map(|p| (p, Vec::new())),
            ProxyConfig::Manual { url, no_proxy } => {
                let proxy = ureq::Proxy::new(url.trim())
                    .map_err(|_| Error::new("download.proxy-invalid").with("proxy", redact(url)))?;
                Some((proxy, no_proxy.clone()))
            }
        }
        .map(|(proxy, bypass)| (agent(Some(proxy.clone())), proxy, bypass));
        let direct = agent(None);
        let public = ureq::Agent::with_parts(
            direct.config().clone(),
            DefaultConnector::default(),
            PublicOnly::default(),
        );
        Ok(Self {
            direct,
            public,
            proxied,
        })
    }

    /// The agent for `url`.
    pub(crate) fn for_url(&self, url: &str) -> &ureq::Agent {
        let Some((agent, _, bypass)) = &self.proxied else {
            return &self.direct;
        };
        let host = url
            .parse::<ureq::http::Uri>()
            .ok()
            .and_then(|uri| uri.host().map(str::to_string));
        match host {
            Some(host) if bypasses(&host, bypass) => &self.direct,
            _ => agent,
        }
    }

    /// The agent for `uri`, which someone else than the user chose. Errors:
    /// `download.address-private` (`url`).
    pub(crate) fn for_public(&self, uri: &ureq::http::Uri) -> Result<&ureq::Agent> {
        check_host(uri)?;
        let agent = self.for_url(&uri.to_string());
        if std::ptr::eq(agent, &self.direct) {
            return Ok(&self.public);
        }
        // The proxy connects: what the name is there cannot be seen, only what it is here.
        check_lookup(uri)?;
        Ok(agent)
    }

    /// The proxy in use for `url`, credentials left out (for logs and diagnostics).
    pub(crate) fn proxy_for(&self, url: &str) -> Option<String> {
        let (_, proxy, _) = self.proxied.as_ref()?;
        if std::ptr::eq(self.for_url(url), &self.direct) {
            return None;
        }
        Some(format!("{}:{}", proxy.host(), proxy.port()))
    }
}

/// Whether `host` is on the no-proxy list: `*`, an exact host or address, or a domain
/// (`example.com` and `.example.com` both cover its subdomains).
pub fn bypasses(host: &str, list: &[String]) -> bool {
    let host = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    list.iter().any(|entry| {
        let entry = entry.trim().to_ascii_lowercase();
        let domain = entry.trim_start_matches("*.").trim_start_matches('.');
        !domain.is_empty()
            && (entry == "*"
                || host == domain
                || host
                    .strip_suffix(domain)
                    .is_some_and(|rest| rest.ends_with('.')))
    })
}

fn tls_config(ca_files: &[PathBuf]) -> Result<TlsConfig> {
    let roots = if ca_files.is_empty() {
        RootCerts::PlatformVerifier
    } else {
        // The platform verifier takes no extra roots: use Mozilla's list and the given ones.
        let mut certs: Vec<Certificate<'static>> = webpki_root_certs::TLS_SERVER_ROOT_CERTS
            .iter()
            .map(|der| Certificate::from_der(der.as_ref()).to_owned())
            .collect();
        for path in ca_files {
            let added = read_pem(path)?;
            if added.is_empty() {
                return Err(
                    Error::new("download.ca-invalid").with("path", path.display().to_string())
                );
            }
            certs.extend(added);
        }
        RootCerts::new_with_certs(&certs)
    };
    Ok(TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(roots)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .build())
}

fn read_pem(path: &PathBuf) -> Result<Vec<Certificate<'static>>> {
    let bytes = fs::read(path).map_err(|e| {
        Error::new("download.ca-unreadable")
            .with("path", path.display().to_string())
            .with("reason", e.kind().to_string())
    })?;
    let mut certs = Vec::new();
    for item in ureq::tls::parse_pem(&bytes) {
        match item {
            Ok(PemItem::Certificate(cert)) => certs.push(cert),
            Ok(_) => {}
            Err(_) => {
                return Err(
                    Error::new("download.ca-invalid").with("path", path.display().to_string())
                );
            }
        }
    }
    Ok(certs)
}

/// `url` without a password.
pub(crate) fn redact(url: &str) -> String {
    match url.split_once("://") {
        Some((scheme, rest)) => match rest.split_once('@') {
            Some((_, host)) => format!("{scheme}://***@{host}"),
            None => url.to_string(),
        },
        None => url.to_string(),
    }
}

#[cfg(test)]
#[path = "network_test.rs"]
mod tests;
