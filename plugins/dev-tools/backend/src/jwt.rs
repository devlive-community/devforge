//! What is in a JSON Web Token. Its signature is not checked: that takes the key.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use devforge_base::{Error, Result};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

use crate::json::laid_out;

fn part(text: &str) -> Result<String> {
    let bytes = URL_SAFE_NO_PAD
        .decode(text.trim_end_matches('='))
        .map_err(|_| Error::new("tools.jwt-invalid"))?;
    String::from_utf8(bytes).map_err(|_| Error::new("tools.jwt-invalid"))
}

/// The JSON object `text` is, and laid out.
fn object(text: &str) -> Result<(Value, String)> {
    let value: Value = serde_json::from_str(text).map_err(|_| Error::new("tools.jwt-invalid"))?;
    if !value.is_object() {
        return Err(Error::new("tools.jwt-invalid"));
    }
    Ok((value, laid_out(text, false)?))
}

/// `{header, payload, algorithm, times: [{id, value}], state}` of the token `given`, with or
/// without `Bearer`; the payload is null when it is encrypted.
pub fn opened(given: &str, zone: &TimeZone, now: Timestamp) -> Result<Value> {
    let given = given.trim();
    let bare = match given.split_at_checked(7) {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("bearer ") => rest,
        _ => given,
    };
    let bare: String = bare.split_whitespace().collect();
    let parts: Vec<&str> = bare.split('.').collect();
    let (header, text) = object(&part(parts[0])?)?;
    let algorithm = header["alg"].as_str().unwrap_or_default();
    match parts.len() {
        3 => {}
        5 => {
            return Ok(json!({
                "header": text, "payload": null, "algorithm": algorithm, "times": [], "state": "encrypted",
            }));
        }
        _ => return Err(Error::new("tools.jwt-invalid")),
    }
    let (claims, payload) = object(&part(parts[1])?)?;
    // Seconds since 1970, with a fraction where the issuer wrote one.
    let moment = |id: &str| {
        let seconds = SignedDuration::try_from_secs_f64(claims[id].as_f64()?).ok()?;
        Timestamp::from_duration(seconds).ok()
    };
    let times: Vec<Value> = ["iat", "nbf", "exp"]
        .iter()
        .filter_map(|id| {
            let at = moment(id)?.to_zoned_datetime(zone.clone());
            Some(json!({ "id": id, "value": at.strftime("%Y-%m-%d %H:%M:%S %:z").to_string() }))
        })
        .collect();
    let state = match (moment("nbf"), moment("exp")) {
        (_, Some(end)) if end <= now => "expired",
        (Some(start), _) if start > now => "early",
        (_, Some(_)) => "current",
        _ => "endless",
    };
    Ok(json!({
        "header": text, "payload": payload, "algorithm": algorithm, "times": times, "state": state,
    }))
}

#[cfg(test)]
#[path = "jwt_test.rs"]
mod tests;
