//! What the companies share: the S3 protocol, with its signature (AWS Signature Version 4).

use std::path::Path;
use std::time::Duration;

use bytes::Bytes;
use hmac::{Hmac, KeyInit, Mac};
use reqwest::{Client, Method, Response};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::io::ReaderStream;

use super::{Done, Files, FilesError, Place, kind_of};
use crate::command::Secret;

/// The most that the companies take in one request.
const MOST: u64 = 5 * 1024 * 1024 * 1024;
/// How long to wait for the next piece of an answer.
const QUIET: Duration = Duration::from_secs(60);
const EMPTY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

/// A bucket of Amazon S3, or of any server that speaks as it does.
#[cfg(feature = "s3")]
#[derive(Clone, Debug)]
pub struct S3 {
    /// Such as `us-east-1`.
    pub region: String,
    /// Its name.
    pub bucket: String,
    /// The access key ID.
    pub key: String,
    /// The secret access key.
    pub secret: Secret,
    /// Another server, such as `http://localhost:9000`. `None` is Amazon.
    pub endpoint: Option<String>,
}

/// A bucket of Cloudflare R2.
#[cfg(feature = "r2")]
#[derive(Clone, Debug)]
pub struct R2 {
    /// The account ID. A bucket of the European jurisdiction adds `.eu` to it.
    pub account: String,
    /// Its name.
    pub bucket: String,
    /// The access key ID of an R2 token.
    pub key: String,
    /// Its secret access key.
    pub secret: Secret,
}

impl Files {
    /// Keeps them in Amazon S3.
    #[cfg(feature = "s3")]
    pub fn s3(to: S3) -> Done<Self> {
        let (base, bucket) = match &to.endpoint {
            Some(e) => (e.clone(), format!("/{}", to.bucket)),
            // The certificate of Amazon does not cover a name with dots...
            None if to.bucket.contains('.') => (format!("https://s3.{}.amazonaws.com", to.region), format!("/{}", to.bucket)),
            None => (format!("https://{}.s3.{}.amazonaws.com", to.bucket, to.region), String::new()),
        };
        Bucket::open(&to.bucket, &base, bucket, to.region, to.key, to.secret)
    }

    /// Keeps them in Cloudflare R2.
    #[cfg(feature = "r2")]
    pub fn r2(to: R2) -> Done<Self> {
        let base = format!("https://{}.r2.cloudflarestorage.com", to.account);
        Bucket::open(&to.bucket, &base, format!("/{}", to.bucket), "auto".into(), to.key, to.secret)
    }
}

pub(super) struct Bucket {
    /// `https://host`, without a path.
    base: String,
    host: String,
    /// What goes before the key: `/bucket`, or nothing when its name is in the host.
    prefix: String,
    region: String,
    key: String,
    secret: Secret,
    http: Client,
}

/// What to upload.
pub(super) enum Load<'a> {
    Bytes(Bytes),
    File(&'a Path),
}

fn hash(data: &[u8]) -> String {
    crate::hex::encode(Sha256::digest(data))
}

fn hmac(key: &[u8], data: &str) -> Vec<u8> {
    // An HMAC takes a key of any length, so this never fails...
    let mut m = Hmac::<Sha256>::new_from_slice(key).unwrap_or_else(|_| unreachable!("a key of any length"));
    m.update(data.as_bytes());
    m.finalize().into_bytes().to_vec()
}

fn now() -> String {
    jiff::Timestamp::now().strftime("%Y%m%dT%H%M%SZ").to_string()
}

/// `https`, or this same machine.
fn host_of(base: &str) -> Option<String> {
    let u = url::Url::parse(base).ok()?;
    let host = u.host_str()?.to_string();
    let here = u.scheme() == "http" && ["localhost", "127.0.0.1", "[::1]"].contains(&host.as_str());
    if !(u.scheme() == "https" || here) || u.path() != "/" || u.query().is_some() || !u.username().is_empty() {
        return None;
    }
    Some(u.port().map_or(host.clone(), |p| format!("{host}:{p}")))
}

fn between<'a>(text: &'a str, a: &str, b: &str) -> Option<&'a str> {
    text.split_once(a)?.1.split_once(b).map(|x| x.0)
}

/// What a bad answer means, in words that say what to repair.
fn refusal(status: u16, body: &str) -> FilesError {
    let code = between(body, "<Code>", "</Code>").unwrap_or("");
    let what = match (code, status) {
        ("NoSuchBucket", _) => "no existe ese bucket en esa cuenta y región",
        ("InvalidAccessKeyId", _) => "no conoce esa llave",
        ("SignatureDoesNotMatch", _) => "el secreto no corresponde a la llave",
        ("RequestTimeTooSkewed", _) => "el reloj de este servidor está mal",
        ("AuthorizationHeaderMalformed" | "PermanentRedirect", _) | (_, 301 | 307) => "el bucket está en otra región",
        (_, 401 | 403) => "la llave no tiene permiso para eso en ese bucket. Necesita leer, escribir y listar",
        _ => "no aceptó la petición",
    };
    let code = if code.is_empty() { String::new() } else { format!(" {code}") };
    FilesError::Refused(format!("El almacenamiento respondió {status}{code}: {what}"))
}

fn down(e: &dyn std::error::Error) -> FilesError {
    let mut e = e;
    while let Some(s) = e.source() {
        e = s;
    }
    let e = e.to_string();
    // Cloudflare has no certificate for an account that does not exist...
    let hint = if e.contains("HandshakeFailure") { ". ¿Está bien escrita la cuenta?" } else { "" };
    FilesError::Down(format!("El almacenamiento no responde: {e}{hint}"))
}

fn silent() -> FilesError {
    FilesError::Down("El almacenamiento dejó de responder".into())
}

impl Bucket {
    fn open(name: &str, base: &str, prefix: String, region: String, key: String, secret: Secret) -> Done<Files> {
        let wrong = |what: &str| FilesError::Refused(format!("{what} del almacenamiento no tiene la forma esperada"));
        let plain = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b));
        if !plain(name) {
            return Err(wrong("El nombre del bucket"));
        }
        if !plain(&region) {
            return Err(wrong("La región"));
        }
        if key.is_empty() || !key.bytes().all(|b| b.is_ascii_alphanumeric()) || secret.expose().is_empty() {
            return Err(wrong("La llave o el secreto"));
        }
        let base = base.trim_end_matches('/').to_string();
        let host = host_of(&base).ok_or_else(|| wrong("La dirección"))?;
        let http = Client::builder()
            .connect_timeout(Duration::from_secs(10))
            // A redirect would take the signature somewhere else...
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| down(&e))?;
        Ok(Files::at(Place::Bucket(std::sync::Arc::new(Self { base, host, prefix, region, key, secret, http }))))
    }

    /// The signature of a canonical request.
    fn sign(&self, canonical: &str, at: &str) -> (String, String) {
        let day = &at[..8];
        let scope = format!("{day}/{}/s3/aws4_request", self.region);
        let mut k = hmac(format!("AWS4{}", self.secret.expose()).as_bytes(), day);
        for part in [&self.region, "s3", "aws4_request"] {
            k = hmac(&k, part);
        }
        let text = format!("AWS4-HMAC-SHA256\n{at}\n{scope}\n{}", hash(canonical.as_bytes()));
        (scope, crate::hex::encode(hmac(&k, &text)))
    }

    /// The headers that sign a request. `extra` goes in order and in lowercase.
    fn headers(&self, method: &str, key: &str, query: &str, sum: &str, extra: &[(&'static str, &str)], at: &str) -> Vec<(&'static str, String)> {
        let mut all: Vec<(&'static str, String)> = extra.iter().map(|(k, v)| (*k, v.to_string())).collect();
        all.extend([("host", self.host.clone()), ("x-amz-content-sha256", sum.into()), ("x-amz-date", at.into())]);
        let names = all.iter().map(|h| h.0).collect::<Vec<_>>().join(";");
        let lines: String = all.iter().map(|(k, v)| format!("{k}:{v}\n")).collect();
        let (scope, sign) = self.sign(&format!("{method}\n{}/{key}\n{query}\n{lines}\n{names}\n{sum}", self.prefix), at);
        all.push(("authorization", format!("AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={names}, Signature={sign}", self.key)));
        // The client writes it by itself, equal to the one signed...
        all.retain(|h| h.0 != "host");
        all
    }

    pub(super) fn link(&self, method: &str, key: &str, seconds: u32) -> Done<String> {
        self.link_at(method, key, seconds, &now())
    }

    fn link_at(&self, method: &str, key: &str, seconds: u32, at: &str) -> Done<String> {
        if !(1..=604_800).contains(&seconds) {
            return Err(FilesError::Refused("Una dirección firmada dura de 1 segundo a 7 días".into()));
        }
        let (names, lines) = match method {
            "PUT" => ("content-type;host", format!("content-type:{}\nhost:{}\n", kind_of(key), self.host)),
            _ => ("host", format!("host:{}\n", self.host)),
        };
        let scope = format!("{}/{}/s3/aws4_request", &at[..8], self.region).replace('/', "%2F");
        let query = format!(
            "X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Credential={}%2F{scope}&X-Amz-Date={at}&X-Amz-Expires={seconds}&X-Amz-SignedHeaders={}",
            self.key,
            names.replace(';', "%3B")
        );
        let path = format!("{}/{key}", self.prefix);
        let (_, sign) = self.sign(&format!("{method}\n{path}\n{query}\n{lines}\n{names}\nUNSIGNED-PAYLOAD"), at);
        Ok(format!("{}{path}?{query}&X-Amz-Signature={sign}", self.base))
    }

    /// Asks up to three times while the company is busy, as they all want. Every request here can be repeated.
    async fn ask(&self, method: Method, key: &str, query: &str, extra: &[(&'static str, &str)], load: &Load<'_>) -> Done<Response> {
        let (sum, size) = match load {
            Load::Bytes(b) if b.is_empty() => (EMPTY.into(), 0),
            Load::Bytes(b) => (hash(b), b.len() as u64),
            Load::File(p) => sum_of(p).await?,
        };
        if size > MOST {
            return Err(FilesError::Refused("El archivo pasa de 5 GB, lo máximo de una subida".into()));
        }
        let mut last = silent();
        for wait in [0, 300, 1200] {
            tokio::time::sleep(Duration::from_millis(wait)).await;
            let mut r = self.http.request(method.clone(), format!("{}{}/{key}{}{query}", self.base, self.prefix, if query.is_empty() { "" } else { "?" }));
            for (k, v) in self.headers(method.as_str(), key, query, &sum, extra, &now()) {
                r = r.header(k, v);
            }
            if method == Method::PUT {
                r = r.header("content-length", size);
                r = match load {
                    Load::Bytes(b) => r.body(b.clone()),
                    Load::File(p) => {
                        let f = tokio::fs::File::open(p).await.map_err(|e| super::folder::disk(&e))?;
                        r.body(reqwest::Body::wrap_stream(ReaderStream::with_capacity(f.take(size), 64 * 1024)))
                    }
                };
            }
            // Enough for a connection of 100 KB per second...
            let r = match tokio::time::timeout(QUIET + Duration::from_secs(size / 100_000), r.send()).await {
                Ok(Ok(r)) => r,
                Ok(Err(e)) => {
                    last = down(&e);
                    continue;
                }
                Err(_) => {
                    last = silent();
                    continue;
                }
            };
            let status = r.status().as_u16();
            if r.status().is_success() || status == 404 && method != Method::PUT {
                return Ok(r);
            }
            let said = tokio::time::timeout(QUIET, r.text()).await.ok().and_then(Result::ok).unwrap_or_default();
            if !matches!(status, 408 | 429 | 500..) {
                return Err(refusal(status, &said));
            }
            last = FilesError::Down(format!("El almacenamiento está ocupado: respondió {status}"));
        }
        Err(last)
    }

    /// Like `ask` without a body, and `None` when there is no such file. A bucket that does not exist also answers 404.
    async fn find(&self, method: Method, key: &str) -> Done<Option<Response>> {
        let r = self.ask(method, key, "", &[], &Load::Bytes(Bytes::new())).await?;
        if r.status().as_u16() != 404 {
            return Ok(Some(r));
        }
        let said = tokio::time::timeout(QUIET, r.text()).await.ok().and_then(Result::ok).unwrap_or_default();
        if said.contains("NoSuchBucket") { Err(refusal(404, &said)) } else { Ok(None) }
    }

    pub(super) async fn put(&self, key: &str, cache: Option<&str>, load: Load<'_>) -> Done<()> {
        let mut extra = vec![("content-type", kind_of(key))];
        if let Some(c) = cache {
            extra.insert(0, ("cache-control", c));
        }
        self.ask(Method::PUT, key, "", &extra, &load).await.map(drop)
    }

    pub(super) async fn get(&self, key: &str) -> Done<Option<Bytes>> {
        let Some(mut r) = self.find(Method::GET, key).await? else { return Ok(None) };
        let mut all = Vec::new();
        while let Some(b) = next(&mut r).await? {
            all.extend_from_slice(&b);
        }
        Ok(Some(all.into()))
    }

    pub(super) async fn get_file(&self, key: &str, to: &Path) -> Done<bool> {
        let Some(mut r) = self.find(Method::GET, key).await? else { return Ok(false) };
        let disk = |e: std::io::Error| super::folder::disk(&e);
        let mut f = tokio::fs::File::create(to).await.map_err(disk)?;
        while let Some(b) = next(&mut r).await? {
            f.write_all(&b).await.map_err(disk)?;
        }
        f.flush().await.map_err(disk)?;
        Ok(true)
    }

    pub(super) async fn size(&self, key: &str) -> Done<Option<u64>> {
        let Some(r) = self.find(Method::HEAD, key).await? else {
            // This answer has no body, so it does not say if what is missing is the bucket. The other one does...
            return self.find(Method::GET, key).await.map(|_| None);
        };
        let size = r.headers().get("content-length").and_then(|v| v.to_str().ok()?.parse().ok());
        size.map(Some).ok_or_else(|| FilesError::Down("El almacenamiento no dijo cuánto pesa el archivo".into()))
    }

    /// The keys that start like this, in pages of a thousand.
    pub(super) async fn list(&self, start: &str) -> Done<Vec<String>> {
        let (mut all, mut page) = (vec![], String::new());
        loop {
            // In this order, because it is signed...
            let query = format!("{page}list-type=2&prefix={}", crate::http::encode(start));
            let r = self.ask(Method::GET, "", &query, &[], &Load::Bytes(Bytes::new())).await?;
            let status = r.status().as_u16();
            let said = tokio::time::timeout(QUIET, r.text()).await.map_err(|_| silent())?.map_err(|e| down(&e))?;
            if status != 200 {
                return Err(refusal(status, &said));
            }
            all.extend(said.split("<Key>").skip(1).filter_map(|k| k.split_once("</Key>")).map(|k| k.0.to_string()));
            match between(&said, "<NextContinuationToken>", "</NextContinuationToken>") {
                Some(t) => page = format!("continuation-token={}&", crate::http::encode(t)),
                None => return Ok(all),
            }
        }
    }

    pub(super) async fn delete(&self, key: &str) -> Done<()> {
        self.find(Method::DELETE, key).await.map(drop)
    }
}

async fn next(r: &mut Response) -> Done<Option<Bytes>> {
    tokio::time::timeout(QUIET, r.chunk()).await.map_err(|_| silent())?.map_err(|e| down(&e))
}

/// The SHA-256 and the size of a file. The company compares it with what arrives, so a cut upload never stays.
async fn sum_of(p: &Path) -> Done<(String, u64)> {
    let disk = |e: std::io::Error| super::folder::disk(&e);
    let mut f = tokio::fs::File::open(p).await.map_err(disk)?;
    let (mut sum, mut size, mut buf) = (Sha256::new(), 0, vec![0; 256 * 1024]);
    loop {
        match f.read(&mut buf).await.map_err(disk)? {
            0 => return Ok((crate::hex::encode(sum.finalize()), size)),
            n => {
                sum.update(&buf[..n]);
                size += n as u64;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bucket(f: &Files) -> &Bucket {
        let Place::Bucket(b) = &f.place else { panic!("no es un bucket") };
        b
    }
    fn abierto(base: &str, prefix: &str, region: &str) -> Done<Files> {
        let secreto = Secret::new("wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY");
        Bucket::open("examplebucket", base, prefix.into(), region.into(), "AKIAIOSFODNN7EXAMPLE".into(), secreto)
    }

    /// The examples that Amazon publishes with its answers: «Authenticating Requests (AWS Signature Version 4)» in the S3 API reference.
    #[test]
    fn la_firma_es_la_de_los_ejemplos_de_amazon() {
        let f = abierto("https://examplebucket.s3.amazonaws.com", "", "us-east-1").unwrap();
        let l = bucket(&f).link_at("GET", "test.txt", 86400, "20130524T000000Z").unwrap();
        assert!(l.ends_with("&X-Amz-Signature=aeeed9bbccd4d02ee5c0109b86d86835f995330da4c265957d157751f604d404"), "{l}");
        // «GET Object» signs one header more, `range`, between `host` and the others...
        let canonico = format!(
            "GET\n/test.txt\n\nhost:examplebucket.s3.amazonaws.com\nrange:bytes=0-9\nx-amz-content-sha256:{EMPTY}\nx-amz-date:20130524T000000Z\n\nhost;range;x-amz-content-sha256;x-amz-date\n{EMPTY}"
        );
        assert_eq!(bucket(&f).sign(&canonico, "20130524T000000Z").1, "f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41");
    }

    #[test]
    fn una_llave_mal_escrita_se_nota_al_arrancar() {
        for mal in ["http://s3.tienda.example", "https://a.example/ruta", "https://u:p@a.example", "a.example"] {
            assert!(abierto(mal, "", "us-east-1").is_err(), "{mal}");
        }
        assert!(abierto("http://localhost:9000/", "", "us-east-1").is_ok() && abierto("https://a.example", "", "").is_err());
        assert!(refusal(403, "<Error><Code>SignatureDoesNotMatch</Code></Error>").to_string().contains("el secreto no corresponde"));
    }

    #[cfg(all(feature = "s3", feature = "r2"))]
    #[test]
    fn cada_empresa_tiene_su_direccion() {
        let (t, s) = (|x: &str| x.to_string(), Secret::new("s"));
        let s3 = |b: &str| Files::s3(S3 { region: t("us-west-2"), bucket: t(b), key: t("K"), secret: s.clone(), endpoint: None }).unwrap();
        let r2 = Files::r2(R2 { account: t("abc.eu"), bucket: t("fotos"), key: t("K"), secret: s.clone() }).unwrap();
        for (f, empieza, region) in [
            (s3("fotos"), "https://fotos.s3.us-west-2.amazonaws.com/a.png?", "us-west-2"),
            (s3("fo.tos"), "https://s3.us-west-2.amazonaws.com/fo.tos/a.png?", "us-west-2"),
            (r2, "https://abc.eu.r2.cloudflarestorage.com/fotos/a.png?", "auto"),
        ] {
            let l = f.link("a.png", 60).unwrap().unwrap();
            assert!(l.starts_with(empieza) && l.contains(&format!("%2F{region}%2Fs3%2F")), "{l}");
            assert!(f.link("a.png", 604_801).is_err());
        }
    }
}
