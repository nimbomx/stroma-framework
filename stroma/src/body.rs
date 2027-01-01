//! The body of a request that nobody read to its end.

use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use axum::body::{Body, Bytes, HttpBody};
use axum::extract::Request;
use axum::http::header;
use http_body_util::BodyExt;
use hyper::body::{Frame, SizeHint};

use crate::http;

/// A body smaller than this arrives almost at once with its request, and the server already copes with it.
const SMALL: u64 = 65_536;
/// What is read for nothing, at most. Past any of these two, the connection closes.
const WASTE: usize = 16 << 20;
const PATIENCE: Duration = Duration::from_secs(5);

/// The same body for the route and for whoever has to finish it.
#[derive(Clone)]
pub(crate) struct Rest(Arc<Mutex<Body>>);

impl HttpBody for Rest {
    type Data = Bytes;
    type Error = axum::Error;
    fn poll_frame(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        Pin::new(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner)).poll_frame(cx)
    }
    fn is_end_stream(&self) -> bool {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).is_end_stream()
    }
    fn size_hint(&self) -> SizeHint {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).size_hint()
    }
}

/// Keeps a hand on the body of `req`, when it is large enough to matter.
pub(crate) fn keep(req: &mut Request) -> Option<Rest> {
    let h = req.headers();
    let large = match http::head(h, "content-length") {
        Some(n) => n.parse::<u64>().is_ok_and(|n| n > SMALL),
        None => h.contains_key(header::TRANSFER_ENCODING),
    };
    // Who sends `Expect` waits for our word before the body, so there is nothing to finish...
    if !large || h.contains_key(header::EXPECT) {
        return None;
    }
    let rest = Rest(Arc::new(Mutex::new(std::mem::take(req.body_mut()))));
    *req.body_mut() = Body::new(rest.clone());
    Some(rest)
}

impl Rest {
    /// Reads what is left. A connection that closes in the middle of a body can lose the answer on its way: a proxy then says 502,
    /// and a browser that the network failed.
    pub(crate) async fn finish(mut self) {
        let _ = tokio::time::timeout(PATIENCE, async {
            let mut read = 0;
            while let Some(Ok(f)) = self.frame().await {
                read += f.data_ref().map_or(0, Bytes::len);
                if read > WASTE {
                    break;
                }
            }
        })
        .await;
    }
}
