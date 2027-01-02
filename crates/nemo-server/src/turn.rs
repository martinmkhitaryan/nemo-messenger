//! Ephemeral TURN credentials (ADR-0035). No identity in the username; no table.

use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::http::uri::Authority;
use axum::http::{header, HeaderMap, Uri};
use rand::Rng;
use ring::hmac;

use nemo_wire::ids;

pub const TURN_TTL_SECS: u64 = 3600;

/// In `NEMO_TURN_URL` this is the address that the device reached the server at. A server in two
/// networks has one address in each of them, and a device may know only one of the networks.
const HOST: &str = "{host}";
const DEFAULT_URL: &str = "turn:{host}:3478";

pub struct TurnCred {
    pub url: String,
    pub username: String,
    pub credential: String,
    pub ttl_secs: u64,
}

pub fn issue(uri: &Uri, headers: &HeaderMap) -> TurnCred {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let expiry = now.saturating_add(TURN_TTL_SECS);
    let mut nonce = [0u8; 16];
    rand::rng().fill_bytes(&mut nonce);
    let username = format!("{expiry}:{}", ids::to_hex(&nonce));
    let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, secret());
    let tag = hmac::sign(&key, username.as_bytes());
    let credential =
        base64::Engine::encode(&base64::engine::general_purpose::STANDARD, tag.as_ref());
    TurnCred {
        url: url_for(
            std::env::var("NEMO_TURN_URL").ok().as_deref(),
            reached_at(uri, headers).as_deref(),
        ),
        username,
        credential,
        ttl_secs: TURN_TTL_SECS,
    }
}

fn url_for(setting: Option<&str>, host: Option<&str>) -> String {
    setting
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_URL)
        .replace(HOST, host.unwrap_or("127.0.0.1"))
}

/// The host that the device asked for, without the port. An IPv6 address keeps its brackets. A
/// web server in front may put its own name for this server into `Host`.
fn reached_at(uri: &Uri, headers: &HeaderMap) -> Option<String> {
    let named = |name: &str| {
        let value = headers.get(name)?.to_str().ok()?;
        value.split(',').next()?.trim().parse::<Authority>().ok()
    };
    named("x-forwarded-host")
        .or_else(|| named(header::HOST.as_str()))
        .or_else(|| uri.authority().cloned())
        .map(|a| a.host().to_owned())
        .filter(|h| !h.is_empty())
}

fn secret() -> &'static [u8] {
    static SECRET: OnceLock<Vec<u8>> = OnceLock::new();
    SECRET
        .get_or_init(|| {
            if let Ok(s) = std::env::var("NEMO_TURN_SECRET") {
                if !s.is_empty() {
                    return s.into_bytes();
                }
            }
            let mut b = vec![0u8; 32];
            rand::rng().fill_bytes(&mut b);
            b
        })
        .as_slice()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(uri: &str, headers: &[(&'static str, &str)]) -> String {
        let headers = headers
            .iter()
            .map(|(name, value)| ((*name).parse().unwrap(), value.parse().unwrap()))
            .collect();
        url_for(None, reached_at(&uri.parse().unwrap(), &headers).as_deref())
    }

    /// One server, in the network at home and in a ZeroTier network.
    #[test]
    fn every_network_gets_its_own_relay_address() {
        for (host, url) in [
            ("192.168.1.20:8443", "turn:192.168.1.20:3478"),
            ("10.147.17.5:8443", "turn:10.147.17.5:3478"),
            ("[fd00::5]:8443", "turn:[fd00::5]:3478"),
            ("nemo.example.org", "turn:nemo.example.org:3478"),
            ("localhost:8443", "turn:localhost:3478"),
        ] {
            assert_eq!(asked("/v1/turn", &[("host", host)]), url);
            // HTTP/2 has no such header.
            assert_eq!(asked(&format!("https://{host}/v1/turn"), &[]), url);
            let behind = [("host", "nemo:8787"), ("x-forwarded-host", host)];
            assert_eq!(asked("/v1/turn", &behind), url);
        }
    }

    #[test]
    fn a_fixed_address_stays_and_nonsense_is_ignored() {
        let host = Some("192.168.1.20");
        let fixed = "turn:relay.example.org:3478?transport=udp";
        assert_eq!(url_for(Some(fixed), host), fixed);
        assert_eq!(
            url_for(Some("turn:{host}:5000"), host),
            "turn:192.168.1.20:5000"
        );
        assert_eq!(url_for(Some(""), host), "turn:192.168.1.20:3478");
        for headers in [&[][..], &[("host", "")], &[("host", "a b/c")]] {
            assert_eq!(asked("/v1/turn", headers), "turn:127.0.0.1:3478");
        }
    }
}
