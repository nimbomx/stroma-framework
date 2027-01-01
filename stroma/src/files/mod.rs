//! Files in a folder or in a bucket: Cloudflare R2 or Amazon S3.
//!
//! Each company is a Cargo feature (`r2`, `s3`), so a program carries only the one that it uses.

#[cfg(any(feature = "s3", feature = "r2"))]
mod bucket;
mod folder;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::Response;
use bytes::Bytes;

#[cfg(feature = "r2")]
pub use bucket::R2;
#[cfg(feature = "s3")]
pub use bucket::S3;

use crate::http::empty;
use crate::queue::Failed;

/// Something went wrong with a file. None of them carries a secret.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FilesError {
    /// The key is not one that every place accepts.
    #[error("`{0}` no sirve de clave: usa letras sin acentos, números, `.`, `-`, `_` y `/`")]
    Key(String),
    /// It will not work until someone repairs it: the bucket, its keys, or the disk.
    #[error("{0}")]
    Refused(String),
    /// It may work later.
    #[error("{0}")]
    Down(String),
}

impl From<FilesError> for Failed {
    fn from(e: FilesError) -> Self {
        match e {
            FilesError::Key(_) => Self::Discard(e.to_string()),
            _ => Self::Retry(e.to_string()),
        }
    }
}

type Done<T> = Result<T, FilesError>;

/// Where the files are. Cloning it is cheap.
///
/// The key of a file is its path, such as `imagenes/3f2a/800.webp`, and its ending says its type.
#[derive(Clone)]
pub struct Files {
    place: Place,
    forever: bool,
}

#[derive(Clone)]
enum Place {
    Folder(Arc<PathBuf>),
    Memory(Arc<Mutex<BTreeMap<String, Bytes>>>),
    #[cfg(any(feature = "s3", feature = "r2"))]
    Bucket(Arc<bucket::Bucket>),
}

const FOREVER: &str = "public, max-age=31536000, immutable";
/// How long the address that `serve` gives lasts, in seconds.
#[cfg(any(feature = "s3", feature = "r2"))]
const GLANCE: u32 = 3600;

/// The type of a file, by the ending of its key. What a browser could run, such as HTML or SVG, is only a download.
pub fn kind_of(key: &str) -> &'static str {
    match key.rsplit_once('.').map_or("", |k| k.1).to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "pdf" => "application/pdf",
        "json" => "application/json",
        "csv" => "text/csv; charset=utf-8",
        "txt" => "text/plain; charset=utf-8",
        "vtt" => "text/vtt; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// The accepted keys mean the same in a disk, in an address and in a signature, so nothing has to be escaped.
fn check(key: &str) -> Done<()> {
    let part = |p: &str| !p.is_empty() && !p.starts_with('.') && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    if key.len() <= 512 && key.split('/').all(part) { Ok(()) } else { Err(FilesError::Key(key.chars().take(100).collect())) }
}

impl Files {
    fn at(place: Place) -> Self {
        Self { place, forever: false }
    }

    /// Keeps them in a folder of this machine, which is created with the first one.
    pub fn folder(path: impl Into<PathBuf>) -> Self {
        Self::at(Place::Folder(Arc::new(path.into())))
    }

    /// Keeps them in memory. For tests.
    pub fn memory() -> Self {
        Self::at(Place::Memory(Arc::default()))
    }

    /// Says that a key never changes its content, as when it comes from its SHA-256. Browsers then keep each file for a year.
    pub fn forever(mut self) -> Self {
        self.forever = true;
        self
    }

    /// Stores a file, over the one that was there.
    pub async fn put(&self, key: &str, data: impl Into<Bytes>) -> Done<()> {
        check(key)?;
        let data = data.into();
        match &self.place {
            Place::Folder(f) => folder::put(f, key, &data).await,
            Place::Memory(m) => {
                m.lock().unwrap_or_else(PoisonError::into_inner).insert(key.into(), data);
                Ok(())
            }
            #[cfg(any(feature = "s3", feature = "r2"))]
            Place::Bucket(b) => b.put(key, self.cache(), bucket::Load::Bytes(data)).await,
        }
    }

    /// Stores a file of this disk without loading it in memory. Up to 5 GB in a bucket.
    pub async fn put_file(&self, key: &str, from: &Path) -> Done<()> {
        check(key)?;
        match &self.place {
            Place::Folder(f) => folder::put_file(f, key, from).await,
            Place::Memory(_) => self.put(key, tokio::fs::read(from).await.map_err(|e| folder::disk(&e))?).await,
            #[cfg(any(feature = "s3", feature = "r2"))]
            Place::Bucket(b) => b.put(key, self.cache(), bucket::Load::File(from)).await,
        }
    }

    /// The whole file, or `None` if there is none with that key.
    pub async fn get(&self, key: &str) -> Done<Option<Bytes>> {
        check(key)?;
        match &self.place {
            Place::Folder(f) => folder::get(f, key).await,
            Place::Memory(m) => Ok(m.lock().unwrap_or_else(PoisonError::into_inner).get(key).cloned()),
            #[cfg(any(feature = "s3", feature = "r2"))]
            Place::Bucket(b) => b.get(key).await,
        }
    }

    /// Copies a file to this disk without loading it in memory. `false` if there is none with that key.
    pub async fn get_file(&self, key: &str, to: &Path) -> Done<bool> {
        check(key)?;
        match &self.place {
            Place::Folder(f) => folder::get_file(f, key, to).await,
            Place::Memory(_) => match self.get(key).await? {
                Some(d) => tokio::fs::write(to, d).await.map(|()| true).map_err(|e| folder::disk(&e)),
                None => Ok(false),
            },
            #[cfg(any(feature = "s3", feature = "r2"))]
            Place::Bucket(b) => b.get_file(key, to).await,
        }
    }

    /// How many bytes it has, or `None` if there is none with that key.
    pub async fn size(&self, key: &str) -> Done<Option<u64>> {
        check(key)?;
        match &self.place {
            Place::Folder(f) => folder::size(f, key).await,
            Place::Memory(m) => Ok(m.lock().unwrap_or_else(PoisonError::into_inner).get(key).map(|d| d.len() as u64)),
            #[cfg(any(feature = "s3", feature = "r2"))]
            Place::Bucket(b) => b.size(key).await,
        }
    }

    /// The keys inside a folder such as `facturas/2027`, and inside those it has, in order. Empty text is everything.
    ///
    /// It reads them all, so it is for maintenance: the page of a person reads its list from your database.
    pub async fn list(&self, folder: &str) -> Done<Vec<String>> {
        let start = if folder.is_empty() {
            String::new()
        } else {
            check(folder)?;
            format!("{folder}/")
        };
        let mut all = match &self.place {
            Place::Folder(f) => folder::list(f, &start).await?,
            Place::Memory(m) => m.lock().unwrap_or_else(PoisonError::into_inner).keys().filter(|k| k.starts_with(&start)).cloned().collect(),
            #[cfg(any(feature = "s3", feature = "r2"))]
            Place::Bucket(b) => b.list(&start).await?,
        };
        // What others left there with a name that no key has could not be read...
        all.retain(|k| check(k).is_ok());
        all.sort();
        Ok(all)
    }

    /// Deletes a file. If there is none, it is already done.
    pub async fn delete(&self, key: &str) -> Done<()> {
        check(key)?;
        match &self.place {
            Place::Folder(f) => folder::delete(f, key).await,
            Place::Memory(m) => {
                m.lock().unwrap_or_else(PoisonError::into_inner).remove(key);
                Ok(())
            }
            #[cfg(any(feature = "s3", feature = "r2"))]
            Place::Bucket(b) => b.delete(key).await,
        }
    }

    /// An address that reads the file straight from the bucket during `seconds`, 7 days at most. Whoever has it can read the file.
    /// `None` when the files are not in a bucket: `serve` works in both cases.
    pub fn link(&self, key: &str, seconds: u32) -> Done<Option<String>> {
        check(key)?;
        self.signed("GET", key, seconds)
    }

    /// An address where a browser leaves the file straight in the bucket, with `PUT` and the `Content-Type` of [`kind_of`].
    /// It does not limit the size: look at `size` before you use the file. `None` when the files are not in a bucket.
    pub fn upload_link(&self, key: &str, seconds: u32) -> Done<Option<String>> {
        check(key)?;
        self.signed("PUT", key, seconds)
    }

    #[cfg_attr(not(any(feature = "s3", feature = "r2")), allow(unused_variables))]
    fn signed(&self, method: &str, key: &str, seconds: u32) -> Done<Option<String>> {
        match &self.place {
            #[cfg(any(feature = "s3", feature = "r2"))]
            Place::Bucket(b) => b.link(method, key, seconds).map(Some),
            _ => Ok(None),
        }
    }

    /// Answers a request for a file. `headers` are those of the request: they may ask for a piece, as the video players do.
    ///
    /// From a bucket, it sends the browser there, so the bytes do not cross this server. Check first that the person may see it.
    pub async fn serve(&self, key: &str, headers: &HeaderMap) -> Response {
        if check(key).is_err() {
            return empty(404);
        }
        let mut r = match &self.place {
            Place::Folder(f) => folder::serve(f, key, headers).await,
            Place::Memory(_) => match self.get(key).await {
                Ok(Some(d)) => folder::answer(key, headers, d.len() as u64, |a, n| Body::from(d.slice(a as usize..(a + n) as usize))),
                _ => return empty(404),
            },
            #[cfg(any(feature = "s3", feature = "r2"))]
            Place::Bucket(b) => {
                let Ok(v) = b.link("GET", key, GLANCE).and_then(|u| HeaderValue::from_str(&u).map_err(|_| FilesError::Key(key.into()))) else {
                    return empty(404);
                };
                // The redirect is kept for less time than its address lasts...
                let keep = HeaderValue::from_static("private, max-age=3000");
                return axum::response::IntoResponse::into_response((axum::http::StatusCode::FOUND, [(header::LOCATION, v), (header::CACHE_CONTROL, keep)]));
            }
        };
        if r.status().is_success() {
            r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static(self.cache().unwrap_or("private, no-cache")));
        }
        r
    }

    fn cache(&self) -> Option<&'static str> {
        self.forever.then_some(FOREVER)
    }

    /// Writes, reads and deletes a small file, to know whether the place and its keys work. The failure says what to repair.
    pub async fn check(&self) -> Done<()> {
        let (key, data) = (format!("stroma-prueba-{}.txt", &crate::auth::secret()[..16]), Bytes::from_static(b"stroma"));
        self.put(&key, data.clone()).await?;
        let read = self.get(&key).await;
        let sized = self.size(&key).await;
        self.delete(&key).await?;
        let gone = self.get(&key).await?;
        if read? != Some(data) || sized? != Some(6) || gone.is_some() {
            return Err(FilesError::Refused("El archivo de prueba no volvió igual, o no se borró".into()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn una_clave_no_sale_de_su_lugar() {
        for bien in ["a", "imagenes/3f/800.webp", "a_b-c.d/e"] {
            assert!(check(bien).is_ok(), "{bien}");
        }
        for mal in ["", "/a", "a/", "a//b", "../a", "a/../b", ".env", "a/.b", "a b", "ñ", "a\\b", "a%2e", "a?b", "a\0"] {
            assert!(check(mal).is_err(), "{mal}");
        }
        assert!(check(&"a".repeat(513)).is_err());
        assert_eq!((kind_of("a/b.WEBP"), kind_of("x.svg"), kind_of("html")), ("image/webp", "application/octet-stream", "application/octet-stream"));
    }
}
