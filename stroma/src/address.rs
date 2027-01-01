//! Which address asks, and how much each one may ask.

use std::net::{IpAddr, Ipv6Addr, SocketAddr};

use axum::http::request::Parts;
use axum::http::{HeaderMap, Method};

use crate::Problem;
use crate::cache::Cache;

/// The address of whoever asks. `Program` leaves in each request the one at the other end of the connection, and `App` corrects it when
/// there are proxies. A route receives it with `#[extract]`. It is private data: do not keep it longer than you need.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Address(pub IpAddr);

impl<S: Send + Sync> axum::extract::FromRequestParts<S> for Address {
    type Rejection = Problem;
    async fn from_request_parts(p: &mut Parts, _: &S) -> Result<Self, Problem> {
        p.extensions.get().copied().ok_or_else(|| Problem::internal("esta petición llegó sin dirección"))
    }
}

/// Only what your own proxies wrote counts: each one adds at the end the address that it saw, and before that anybody writes what they want.
pub(crate) fn seen(peer: IpAddr, headers: &HeaderMap, proxies: usize) -> Address {
    if proxies == 0 {
        return Address(peer.to_canonical());
    }
    let said: Vec<&str> = headers.get_all("x-forwarded-for").iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(',')).collect();
    let from = proxies.checked_sub(1).and_then(|n| said.iter().rev().nth(n)).and_then(|t| read(t.trim()));
    Address(from.unwrap_or(peer).to_canonical())
}

/// Some proxies add the port.
fn read(t: &str) -> Option<IpAddr> {
    t.parse().ok().or_else(|| t.parse::<SocketAddr>().ok().map(|a| a.ip())).or_else(|| t.strip_prefix('[')?.strip_suffix(']')?.parse().ok())
}

/// Whoever has an IPv6 address has a whole network of them, so the network counts as one.
pub(crate) fn group(a: IpAddr) -> String {
    match a {
        IpAddr::V4(a) => a.to_string(),
        IpAddr::V6(a) => {
            let [x, y, z, w, ..] = a.segments();
            format!("{}/64", Ipv6Addr::new(x, y, z, w, 0, 0, 0, 0))
        }
    }
}

#[derive(Clone)]
struct Rule {
    under: Option<String>,
    max: i64,
    seconds: i64,
}

/// How many requests each address may send. Give it to `App::per_address`.
#[derive(Clone)]
pub struct PerAddress {
    cache: Cache,
    rules: Vec<Rule>,
}

impl PerAddress {
    /// Counts in `cache`. With `Cache::memory`, each process counts apart.
    pub fn new(cache: &Cache) -> Self {
        Self { cache: cache.clone(), rules: vec![] }
    }
    /// At most `max` requests of any kind in these seconds.
    pub fn all(mut self, max: i64, seconds: i64) -> Self {
        self.rules.push(Rule { under: None, max, seconds });
        self
    }
    /// At most `max` requests that change something, such as a form, on `path` and what is under it.
    pub fn writes(mut self, path: &str, max: i64, seconds: i64) -> Self {
        self.rules.push(Rule { under: Some(path.trim_end_matches('/').into()), max, seconds });
        self
    }

    pub(crate) async fn check(&self, Address(a): Address, method: &Method, path: &str) -> Result<(), Problem> {
        for (i, r) in self.rules.iter().enumerate() {
            let counts = r.under.as_deref().is_none_or(|u| {
                !matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) && path.strip_prefix(u).is_some_and(|t| t.is_empty() || t.starts_with('/'))
            });
            if !counts || path == "/up" {
                continue;
            }
            match self.cache.allow(&format!("address:{i}:{}", group(a)), r.max, r.seconds).await {
                Ok(true) => {}
                Ok(false) => return Err(Problem::too_many(r.seconds)),
                // A cache that is down must not close the site...
                Err(e) => tracing::warn!("sin límite por dirección: {e}"),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_cuenta_lo_que_escribio_tu_proxy() {
        let peer: IpAddr = "10.0.0.1".parse().unwrap();
        let mut h = HeaderMap::new();
        h.append("x-forwarded-for", "1.1.1.1, 2.2.2.2".parse().unwrap());
        h.append("x-forwarded-for", "3.3.3.3:80".parse().unwrap());
        let visto = |n| seen(peer, &h, n).0.to_string();
        assert_eq!([visto(0), visto(1), visto(2), visto(3), visto(4)], ["10.0.0.1", "3.3.3.3", "2.2.2.2", "1.1.1.1", "10.0.0.1"]);
        h.insert("x-forwarded-for", "nadie".parse().unwrap());
        assert_eq!(seen(peer, &h, 1).0, peer);
        assert_eq!(seen("::ffff:9.9.9.9".parse().unwrap(), &h, 0).0.to_string(), "9.9.9.9");
        assert_eq!(group("2001:db8:1:2:3::9".parse().unwrap()), "2001:db8:1:2::/64");
        assert_eq!(read("[2001:db8::1]:443"), read("2001:db8::1"));
    }
}
