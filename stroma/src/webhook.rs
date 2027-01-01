//! Notices that another company signs with a shared secret: a payment, a message, a push to a repository.
//!
//! The signature covers the exact bytes that arrived, so a route asks for them with `#[extract] body: Bytes` and reads them after checking.

use aws_lc_rs::hmac::{Context, HMAC_SHA256, Key};

use crate::auth::same;
use crate::command::Secret;

/// How many seconds a dated notice is good for. Somebody could have kept an older one to send it again.
pub const FRESH: i64 = 300;

/// The HMAC-SHA256 of these parts, one after another, in hexadecimal. A test uses it to sign as the other company does.
pub fn sign(secret: &Secret, parts: &[&[u8]]) -> String {
    let mut c = Context::with_key(&Key::new(HMAC_SHA256, secret.expose().as_bytes()));
    parts.iter().for_each(|p| c.update(p));
    crate::hex::encode(c.sign())
}

/// Whether `given`, in hexadecimal, is the signature of these parts. It takes the same time when it is and when it is not.
///
/// An empty secret signs nothing: a setting that somebody forgot does not let everyone in.
pub fn signed(secret: &Secret, parts: &[&[u8]], given: &str) -> bool {
    !secret.expose().is_empty() && same(&given.to_ascii_lowercase(), &sign(secret, parts))
}

/// Checks a header such as `sha256=5d1c…`, which Meta sends in `X-Hub-Signature-256`, and GitHub too.
///
/// It has no date, so a repeated notice also passes: keep its id as `UNIQUE`.
pub fn hub(secret: &Secret, header: &str, body: &[u8]) -> bool {
    header.strip_prefix("sha256=").is_some_and(|given| signed(secret, &[body], given))
}

/// Checks a header such as `t=1735689600,v1=5d1c…`, which Stripe sends in `Stripe-Signature`. `now` comes from `Db::now`.
///
/// It refuses what is more than `FRESH` seconds old. While they change your secret, the header carries one signature for each, and one is enough.
pub fn stripe(secret: &Secret, header: &str, body: &[u8], now: i64) -> bool {
    let parts = || header.split(',').filter_map(|p| p.trim().split_once('='));
    let Some((_, at)) = parts().find(|p| p.0 == "t") else { return false };
    at.parse::<i64>().is_ok_and(|t| now.abs_diff(t) <= FRESH as u64) && parts().any(|p| p.0 == "v1" && signed(secret, &[at.as_bytes(), b".", body], p.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_pasa_lo_firmado_y_reciente() {
        // The example that GitHub publishes for its notices.
        let s = Secret::new("It's a Secret to Everybody");
        let github = "sha256=757107ea0eb2509fc211221cce984b8a37570b6d7586c22c46f4379c8b043e17";
        assert!(hub(&s, github, b"Hello, World!"));
        assert!(!hub(&s, github, b"Hello, World") && !hub(&s, &github[7..], b"Hello, World!") && !hub(&s, "", b""));

        let good = sign(&s, &[b"1000.", b"{}"]);
        let h = format!("t=1000, v1={}, v1={good},v0=x", "0".repeat(64));
        assert!(stripe(&s, &h, b"{}", 1000) && stripe(&s, &h, b"{}", 1300) && stripe(&s, &h, b"{}", 700));
        assert!(!stripe(&s, &h, b"{}", 1301) && !stripe(&s, &h, b"{ }", 1000) && !stripe(&s, &h.replace("t=1000", "t=1001"), b"{}", 1000));
        for no in ["", "t=1000", "v1=", "t=,v1=", &format!("v1={good}"), &format!("t=1000,v0={good}")] {
            assert!(!stripe(&s, no, b"{}", 1000), "{no}");
        }
        let none = Secret::new("");
        assert!(!hub(&none, &format!("sha256={}", sign(&none, &[b"{}"])), b"{}"));
    }
}
