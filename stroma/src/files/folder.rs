//! Files in a folder of this machine.

use std::io::{ErrorKind, SeekFrom};
use std::path::{Path, PathBuf};

use axum::body::Body;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use tokio::fs;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;

use super::{Done, FilesError, kind_of};
use crate::http::empty;

pub(super) fn disk(e: &std::io::Error) -> FilesError {
    FilesError::Refused(format!("El disco no pudo con el archivo: {e}"))
}

/// `None` for what is not there.
fn seen<T>(r: std::io::Result<T>) -> Done<Option<T>> {
    match r {
        Ok(x) => Ok(Some(x)),
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory | ErrorKind::IsADirectory) => Ok(None),
        Err(e) => Err(disk(&e)),
    }
}

/// Another name in the same folder. Its dot makes it impossible as a key, so nobody reads half a file.
async fn beside(folder: &Path, key: &str) -> Done<(PathBuf, PathBuf)> {
    let to = folder.join(key);
    let up = to.parent().unwrap_or(folder);
    fs::create_dir_all(up).await.map_err(|e| disk(&e))?;
    Ok((up.join(format!(".{}", &crate::auth::secret()[..24])), to))
}

async fn settle(done: std::io::Result<()>, half: &Path, to: &Path) -> Done<()> {
    let r = match done {
        Ok(()) => fs::rename(half, to).await,
        e => e,
    };
    if r.is_err() {
        let _ = fs::remove_file(half).await;
    }
    r.map_err(|e| disk(&e))
}

pub(super) async fn put(folder: &Path, key: &str, data: &[u8]) -> Done<()> {
    let (half, to) = beside(folder, key).await?;
    settle(fs::write(&half, data).await, &half, &to).await
}

pub(super) async fn put_file(folder: &Path, key: &str, from: &Path) -> Done<()> {
    let (half, to) = beside(folder, key).await?;
    settle(fs::copy(from, &half).await.map(drop), &half, &to).await
}

pub(super) async fn get(folder: &Path, key: &str) -> Done<Option<Bytes>> {
    Ok(seen(fs::read(folder.join(key)).await)?.map(Bytes::from))
}

pub(super) async fn get_file(folder: &Path, key: &str, to: &Path) -> Done<bool> {
    let from = folder.join(key);
    if size(folder, key).await?.is_none() {
        return Ok(false);
    }
    fs::copy(from, to).await.map(|_| true).map_err(|e| disk(&e))
}

pub(super) async fn size(folder: &Path, key: &str) -> Done<Option<u64>> {
    Ok(seen(fs::metadata(folder.join(key)).await)?.filter(|m| m.is_file()).map(|m| m.len()))
}

/// The keys of every file under `start`, which is empty or ends with `/`.
pub(super) async fn list(folder: &Path, start: &str) -> Done<Vec<String>> {
    let (mut all, mut left) = (vec![], vec![start.to_string()]);
    while let Some(here) = left.pop() {
        let Some(mut dir) = seen(fs::read_dir(folder.join(&here)).await)? else { continue };
        while let Some(e) = dir.next_entry().await.map_err(|e| disk(&e))? {
            let key = format!("{here}{}", e.file_name().to_string_lossy());
            let kind = e.file_type().await.map_err(|e| disk(&e))?;
            if kind.is_dir() {
                left.push(format!("{key}/"));
            } else if kind.is_file() {
                all.push(key);
            }
        }
    }
    Ok(all)
}

pub(super) async fn delete(folder: &Path, key: &str) -> Done<()> {
    seen(fs::remove_file(folder.join(key)).await).map(drop)
}

pub(super) async fn serve(folder: &Path, key: &str, headers: &HeaderMap) -> Response {
    let Ok(mut f) = fs::File::open(folder.join(key)).await else { return empty(404) };
    let Some(size) = f.metadata().await.ok().filter(|m| m.is_file()).map(|m| m.len()) else { return empty(404) };
    if let Some(Some((a, _))) = piece(headers, size)
        && f.seek(SeekFrom::Start(a)).await.is_err()
    {
        return empty(500);
    }
    answer(key, headers, size, |_, n| Body::from_stream(ReaderStream::with_capacity(f.take(n), 64 * 1024)))
}

/// The piece that `Range` asks for, as its start and its length. `Some(None)` is a piece that does not exist.
/// Several pieces at once, or a form that we do not know, get the whole file, as the standard allows.
fn piece(h: &HeaderMap, size: u64) -> Option<Option<(u64, u64)>> {
    // `If-Range` compares versions, and we give none...
    if h.contains_key(header::IF_RANGE) {
        return None;
    }
    let (a, b) = h.get(header::RANGE)?.to_str().ok()?.strip_prefix("bytes=")?.split_once('-')?;
    let (a, b) = match (a.trim(), b.trim()) {
        ("", n) => (size.saturating_sub(n.parse().ok()?), if n == "0" { 0 } else { size }),
        (a, "") => (a.parse().ok()?, size),
        (a, b) => {
            let (a, b): (u64, u64) = (a.parse().ok()?, b.parse().ok()?);
            if b < a {
                return None;
            }
            (a, size.min(b.saturating_add(1)))
        }
    };
    Some((a < b).then(|| (a, b - a)))
}

/// `body` receives where to start and how many bytes to send.
pub(super) fn answer(key: &str, headers: &HeaderMap, size: u64, body: impl FnOnce(u64, u64) -> Body) -> Response {
    let (status, a, n) = match piece(headers, size) {
        None => (StatusCode::OK, 0, size),
        Some(Some((a, n))) => (StatusCode::PARTIAL_CONTENT, a, n),
        Some(None) => return (StatusCode::RANGE_NOT_SATISFIABLE, [(header::CONTENT_RANGE, format!("bytes */{size}"))]).into_response(),
    };
    let mut r = (
        status,
        [
            (header::CONTENT_TYPE, kind_of(key)),
            (header::ACCEPT_RANGES, "bytes"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            // What someone uploaded never acts as a page of the site...
            (header::CONTENT_SECURITY_POLICY, "default-src 'none'; sandbox"),
        ],
        [(header::CONTENT_LENGTH, n.to_string())],
        body(a, n),
    )
        .into_response();
    if status == StatusCode::PARTIAL_CONTENT
        && let Ok(v) = format!("bytes {a}-{}/{size}", a + n - 1).parse()
    {
        r.headers_mut().insert(header::CONTENT_RANGE, v);
    }
    r
}
