//! The answer to what goes wrong, as RFC 9457 asks.

use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

/// One rejected field, as the client sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldError {
    /// The name of the field in the request.
    pub field: String,
    /// What is wrong with it.
    pub message: String,
}

/// An answer that stops the request, with `application/problem+json`. Every failure of a module becomes one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// From 400 to 599.
    pub status: u16,
    /// The sentence for the person, or for the model that called a tool.
    pub detail: String,
    /// The rejected fields, when it was a validation.
    pub errors: Vec<FieldError>,
    headers: Vec<(HeaderName, HeaderValue)>,
}

impl Problem {
    /// `Problem::new(404, "Esa tarea no existe.")`.
    pub fn new(status: u16, detail: impl Into<String>) -> Self {
        Self { status, detail: detail.into(), errors: Vec::new(), headers: Vec::new() }
    }

    /// Something broke on our side. The reason goes to the log, never to who asks.
    pub fn internal(why: impl std::fmt::Display) -> Self {
        let why = why.to_string();
        tracing::error!("{why}");
        crate::command::note(why);
        Self::new(503, crate::command::BROKEN)
    }

    /// A 429, with how many seconds to wait, also in words for a person.
    pub fn too_many(seconds: i64) -> Self {
        let wait = match seconds {
            ..=1 => "un segundo".into(),
            2..=90 => format!("{seconds} segundos"),
            91..=5400 => format!("{} minutos", (seconds as u64).div_ceil(60)),
            _ => format!("{} horas", (seconds as u64).div_ceil(3600)),
        };
        Self::new(429, format!("Demasiadas peticiones. Espera {wait}.")).header(header::RETRY_AFTER, &seconds.to_string())
    }

    /// A 422 with every field that was rejected.
    pub fn fields(errors: Vec<FieldError>) -> Self {
        Self { errors, ..Self::new(422, "Datos no válidos") }
    }

    /// Adds a header, such as `Retry-After`. A value that cannot travel in one is left out.
    pub fn header(mut self, name: HeaderName, value: &str) -> Self {
        if let Ok(v) = HeaderValue::from_str(value) {
            self.headers.push((name, v));
        }
        self
    }

    /// The same in one text, with the fields. It is what a model reads.
    pub fn text(&self) -> String {
        if self.errors.is_empty() {
            return self.detail.clone();
        }
        let list: Vec<_> = self.errors.iter().map(|e| format!("`{}` {}", e.field, e.message)).collect();
        format!("{}: {}.", self.detail, list.join(", "))
    }
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text())
    }
}
impl std::error::Error for Problem {}

#[derive(Serialize)]
struct Body<'a> {
    title: &'a str,
    status: u16,
    detail: &'a str,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    errors: &'a [FieldError],
}

impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        let status = StatusCode::from_u16(self.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        let body = Body { title: status.canonical_reason().unwrap_or("Error"), status: status.as_u16(), detail: &self.detail, errors: &self.errors };
        let body = serde_json::to_vec(&body).unwrap_or_default();
        let mut r = (status, [(header::CONTENT_TYPE, "application/problem+json")], body).into_response();
        for (k, v) in &self.headers {
            r.headers_mut().append(k, v.clone());
        }
        // `App::error_page` draws it again for a person...
        r.extensions_mut().insert(self);
        r
    }
}
