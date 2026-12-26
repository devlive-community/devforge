//! Which addresses belong to the public internet, for requests whose address someone else than
//! the user chose: those must not reach this computer, its network or a cloud's metadata.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};

use devforge_base::{Error, Result};
use ureq::config::Config;
use ureq::http::Uri;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::NextTimeout;

/// Names that never are public, whatever they resolve to; with what is below them.
const PRIVATE_NAMES: [&str; 6] = [
    "localhost",
    "local",
    "internal",
    "lan",
    "home.arpa",
    "localdomain",
];

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_documentation()
        || a == 0
        || a >= 224
        || (a == 100 && (64..128).contains(&b))
        || (a, b, c) == (192, 0, 0)
        || (a == 198 && (b == 18 || b == 19))
        // The host of a virtual machine at Azure.
        || ip == Ipv4Addr::new(168, 63, 129, 16))
}

/// The IPv4 address that `ip` stands for, if it does.
fn within(ip: Ipv6Addr) -> Option<Ipv4Addr> {
    let s = ip.segments();
    let last = |high: u16, low: u16| Ipv4Addr::from((u32::from(high) << 16) | u32::from(low));
    match s {
        // Mapped, compatible and translated (NAT64) ones.
        [0, 0, 0, 0, 0, 0 | 0xffff, high, low] | [0x64, 0xff9b, 0, 0, 0, 0, high, low] => {
            Some(last(high, low))
        }
        [0x2002, high, low, ..] => Some(last(high, low)),
        _ => None,
    }
}

/// Whether `ip` is an address of the public internet.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => public_v4(ip),
        IpAddr::V6(ip) => match within(ip) {
            Some(ip) => public_v4(ip),
            // Only 2000::/3 is given out; 2001:db8::/32 is for documentation.
            None => {
                let s = ip.segments();
                s[0] & 0xe000 == 0x2000 && (s[0], s[1]) != (0x2001, 0xdb8)
            }
        },
    }
}

/// Whether a name may resolve to `ip`. Local proxies that take over the whole network answer
/// every name with an address of 198.18.0.0/15 and look the real one up themselves.
fn may_be(ip: IpAddr) -> bool {
    let stand_in = matches!(ip, IpAddr::V4(ip) if matches!(ip.octets(), [198, 18 | 19, ..]));
    stand_in || is_public(ip)
}

pub(crate) fn refused(url: &str) -> Error {
    Error::new("download.address-private").with("url", url)
}

/// Refuses `uri` when its host names something private without a lookup.
pub(crate) fn check_host(uri: &Uri) -> Result<()> {
    let url = uri.to_string();
    let host = uri.host().unwrap_or_default();
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let private = match host.parse::<IpAddr>() {
        Ok(ip) => !is_public(ip),
        Err(_) => PRIVATE_NAMES.iter().any(|name| {
            host.strip_suffix(name)
                .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
        }),
    };
    if host.is_empty() || private {
        return Err(refused(&url));
    }
    Ok(())
}

/// Looks names up as usual and refuses those with a private address. The connection is made to
/// what was looked at here, so a name cannot answer differently the second time.
#[derive(Debug, Default)]
pub(crate) struct PublicOnly(DefaultResolver);

/// Marks the refusal on its way through the HTTP library.
const MARK: &str = "address-private";

impl Resolver for PublicOnly {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> std::result::Result<ResolvedSocketAddrs, ureq::Error> {
        let found = self.0.resolve(uri, config, timeout)?;
        if found.iter().all(|address| may_be(address.ip())) {
            Ok(found)
        } else {
            Err(ureq::Error::Io(std::io::Error::other(MARK)))
        }
    }
}

/// Whether `error` is the refusal of [`PublicOnly`].
pub(crate) fn is_refusal(error: &ureq::Error) -> bool {
    matches!(error, ureq::Error::Io(e) if e.get_ref().is_some_and(|e| e.to_string() == MARK))
}

/// Refuses `url` when its host resolves to something private here. For requests a proxy makes,
/// which looks the name up itself: one that is not known here is left to it.
pub(crate) fn check_lookup(uri: &Uri) -> Result<()> {
    let host = uri.host().unwrap_or_default();
    let found = (host, uri.port_u16().unwrap_or(443)).to_socket_addrs();
    if found.is_ok_and(|mut all| all.any(|address| !may_be(address.ip()))) {
        return Err(refused(&uri.to_string()));
    }
    Ok(())
}

/// Where `location`, answered by `base`, leads to; only addresses of the web.
pub(crate) fn led_to(base: &Uri, location: &str) -> Option<String> {
    let scheme = base.scheme_str()?;
    let authority = base.authority()?;
    let location = location.trim().split('#').next().unwrap_or_default();
    let lower = location.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Some(location.to_string());
    }
    if let Some(rest) = location.strip_prefix("//") {
        return Some(format!("{scheme}://{rest}"));
    }
    if location.starts_with('/') {
        return Some(format!("{scheme}://{authority}{location}"));
    }
    if let Some(query) = location.strip_prefix('?') {
        return Some(format!("{scheme}://{authority}{}?{query}", base.path()));
    }
    // Another scheme (`file:`) is none of the web.
    let first = location.split(['/', '?']).next().unwrap_or_default();
    if first.contains(':') {
        return None;
    }
    let folder = base
        .path()
        .rsplit_once('/')
        .map_or("", |(folder, _)| folder);
    Some(format!("{scheme}://{authority}{folder}/{location}"))
}

#[cfg(test)]
#[path = "public_test.rs"]
mod tests;
