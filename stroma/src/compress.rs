//! When an answer travels compressed.

use std::convert::Infallible;

use axum::extract::Request;
use axum::http::{HeaderMap, StatusCode, Version, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use tower::ServiceExt;
use tower_http::compression::Compression;
use tower_http::compression::predicate::{Predicate, SizeAbove};

use crate::http;

/// Which answers `App` compresses with gzip, for whoever asks for it. Only text of more than 1 KiB, and never a stream of events.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Compress {
    /// What cannot hold a secret: the answers to who shows neither a cookie nor a token, and those that say `Cache-Control: public`.
    ///
    /// The size of a compressed answer tells if two parts of it are alike. When one is a secret and another comes from somebody else,
    /// that person can guess the secret by looking at sizes. The attack is known as BREACH, and TLS does not stop it.
    #[default]
    Safe,
    /// Also the private ones. Choose it when no answer mixes a secret with something that another person writes.
    All,
    /// Nothing.
    Off,
}

impl Compress {
    /// Whether it is worth looking at the answer of this request.
    pub(crate) fn wants(self, h: &HeaderMap) -> bool {
        self != Self::Off && h.get_all(header::ACCEPT_ENCODING).iter().any(|v| v.to_str().is_ok_and(|v| v.contains("gzip")))
    }

    pub(crate) async fn run(self, req: Request, next: Next) -> Response {
        let known = req.headers().contains_key(header::COOKIE) || req.headers().contains_key(header::AUTHORIZATION);
        let may = move |_: StatusCode, _: Version, h: &HeaderMap, _: &axum::http::Extensions| text(h) && (self == Self::All || open(h, known));
        let inner = Compression::new(next).compress_when(SizeAbove::new(1024).and(may));
        inner.oneshot(req).await.unwrap_or_else(|e: Infallible| match e {}).into_response()
    }
}

/// Whether nobody would mind that another person guessed this answer.
fn open(h: &HeaderMap, known: bool) -> bool {
    let says = |what: &str| http::head(h, "cache-control").is_some_and(|c| c.split(',').any(|p| p.trim().eq_ignore_ascii_case(what)));
    says("public") || (!known && !says("no-store") && !says("private") && !h.contains_key(header::SET_COOKIE))
}

/// Whether it is text, and the same text whatever its form: a strong `ETag` promises the exact bytes.
fn text(h: &HeaderMap) -> bool {
    let kind = http::head(h, "content-type").unwrap_or("").split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let exact = http::head(h, "etag").is_some_and(|e| !e.starts_with("W/"));
    let named = ["application/json", "application/javascript", "application/xml"].contains(&&*kind);
    !exact && kind != "text/event-stream" && (named || kind.starts_with("text/") || kind.ends_with("+json") || kind.ends_with("+xml"))
}
