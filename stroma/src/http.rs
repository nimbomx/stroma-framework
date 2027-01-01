//! What reads a request and writes an answer. The extractors are those of axum, with failures that a person understands.

use axum::extract::{FromRequest, FromRequestParts, Request};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::Problem;

/// Values of the path, by name.
#[derive(Debug, Clone)]
pub struct Path<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned + Send> FromRequestParts<S> for Path<T> {
    type Rejection = Problem;
    async fn from_request_parts(p: &mut Parts, s: &S) -> Result<Self, Problem> {
        match axum::extract::Path::<T>::from_request_parts(p, s).await {
            Ok(x) => Ok(Self(x.0)),
            Err(_) => Err(Problem::new(404, "Esa dirección no existe.")),
        }
    }
}

/// Values of the query. One that is sent many times fits in a `Vec`.
#[derive(Debug, Clone)]
pub struct Query<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned> FromRequestParts<S> for Query<T> {
    type Rejection = Problem;
    async fn from_request_parts(p: &mut Parts, _: &S) -> Result<Self, Problem> {
        serde_html_form::from_str(p.uri.query().unwrap_or_default())
            .map(Self)
            .map_err(|e| Problem::new(400, format!("La consulta no se entiende: {}.", reason(&e))))
    }
}

/// A JSON body.
#[derive(Debug, Clone)]
pub struct Json<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned> FromRequest<S> for Json<T> {
    type Rejection = Problem;
    async fn from_request(r: Request, s: &S) -> Result<Self, Problem> {
        use axum::extract::rejection::JsonRejection as J;
        match axum::Json::<T>::from_request(r, s).await {
            Ok(x) => Ok(Self(x.0)),
            Err(J::JsonDataError(e)) => Err(Problem::new(422, format!("El cuerpo no tiene la forma esperada: {}.", reason(&e)))),
            Err(J::JsonSyntaxError(_)) => Err(Problem::new(400, "El cuerpo no es un JSON válido.")),
            Err(J::MissingJsonContentType(_)) => Err(Problem::new(415, "Manda el cuerpo con `Content-Type: application/json`.")),
            Err(e) => Err(body_problem(e.status())),
        }
    }
}

/// The body of an HTML form. A field that is sent many times, such as a group of checkboxes, fits in a `Vec`.
#[derive(Debug, Clone)]
pub struct Form<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned> FromRequest<S> for Form<T> {
    type Rejection = Problem;
    async fn from_request(r: Request, s: &S) -> Result<Self, Problem> {
        crate::form::read(&crate::form::body(r, s).await?).map(Self)
    }
}

/// The innermost cause, which is the one that names the field.
fn reason(e: &dyn std::error::Error) -> String {
    let mut e = e;
    while let Some(inner) = e.source() {
        e = inner;
    }
    e.to_string()
}

pub(crate) fn body_problem(status: StatusCode) -> Problem {
    if status == StatusCode::PAYLOAD_TOO_LARGE {
        Problem::new(413, "El cuerpo es demasiado grande.")
    } else {
        Problem::new(400, "El cuerpo llegó incompleto.")
    }
}

/// Who asks, as the guard left it. `#[api(guard = ...)]` uses it, and so may a layer of `Module::layer_fn`.
#[derive(Debug, Clone)]
pub struct Who<T>(pub T);

impl<S: Send + Sync, T: Clone + Send + Sync + 'static> FromRequestParts<S> for Who<T> {
    type Rejection = Problem;
    async fn from_request_parts(p: &mut Parts, _: &S) -> Result<Self, Problem> {
        p.extensions.get::<Self>().cloned().ok_or_else(|| Problem::internal("una ruta con guard corrió sin su guard"))
    }
}

/// A JSON answer.
pub fn json<T: Serialize>(status: u16, value: &T) -> Response {
    match serde_json::to_vec(value) {
        Ok(b) => (code(status), [(header::CONTENT_TYPE, "application/json")], b).into_response(),
        Err(e) => Problem::internal(format!("una respuesta no cabe en JSON: {e}")).into_response(),
    }
}

/// A plain text answer.
pub fn text(status: u16, value: String) -> Response {
    (code(status), value).into_response()
}

/// An answer without a body.
pub fn empty(status: u16) -> Response {
    code(status).into_response()
}

/// Sends the browser to `to` with a new `GET`, as after a form. If `to` is another site, use `leave`.
pub fn see_other(to: &str) -> Response {
    match axum::http::HeaderValue::from_str(to) {
        Ok(v) => (StatusCode::SEE_OTHER, [(header::LOCATION, v)]).into_response(),
        Err(_) => Problem::internal("una redirección no cabe en un encabezado").into_response(),
    }
}

/// Takes the person who sent a form to a page of another company, such as the one where they pay.
///
/// A redirect does not work there: with `form-action 'self'` in the page of the form, the browser stops it and shows nothing.
/// This answers a page that goes on by itself, so that no page has to open its policy. The other site does not see where they came from.
///
/// ```
/// let r = stroma::http::leave("https://checkout.stripe.com/c/pay/cs_1");
/// assert_eq!(r.status(), 200);
/// ```
pub fn leave(to: &str) -> Response {
    let Some(to) = url::Url::parse(to).ok().filter(|u| matches!(u.scheme(), "https" | "http") && u.has_host()) else {
        return Problem::internal("`http::leave` pide una dirección completa, con https").into_response();
    };
    let page = maud::html! {
        (maud::DOCTYPE)
        html lang="es" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                meta http-equiv="refresh" content={ "0;url=" (to) };
                title { "Un momento" }
            }
            body { main { h1 { "Un momento" } p { a href=(to) { "Continuar a " (to.host_str().unwrap_or_default()) } } } }
        }
    };
    let headers = [
        ("content-security-policy", "default-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors 'none'"),
        ("cache-control", "no-store"),
        ("referrer-policy", "no-referrer"),
        ("x-content-type-options", "nosniff"),
    ];
    (headers, page).into_response()
}

/// Whether a form of this site was answered with a redirect to another one, which its page may not allow.
pub(crate) fn stops_at_the_door(answer: &Response, host: &str) -> bool {
    answer.status() == StatusCode::SEE_OTHER
        && answer.extensions().get::<Allowed>().is_none()
        && head(answer.headers(), "location").and_then(|l| url::Url::parse(l).ok()).is_some_and(|u| {
            let there = u.port().map_or(u.host_str().unwrap_or_default().to_string(), |p| format!("{}:{p}", u.host_str().unwrap_or_default()));
            there != host
        })
}

/// The page of this form already named in its policy where it ends.
#[derive(Clone, Copy)]
pub(crate) struct Allowed;

fn code(status: u16) -> StatusCode {
    StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR)
}

/// The text of a header, or nothing.
pub fn head<'a>(h: &'a HeaderMap, name: &str) -> Option<&'a str> {
    h.get(name)?.to_str().ok()
}

/// The secret of `Authorization: Bearer`.
pub fn bearer(h: &HeaderMap) -> Option<&str> {
    let (kind, rest) = head(h, "authorization")?.split_once(' ')?;
    kind.eq_ignore_ascii_case("bearer").then(|| rest.trim())
}

/// The value of a cookie.
pub fn cookie<'a>(h: &'a HeaderMap, name: &str) -> Option<&'a str> {
    h.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).find_map(|p| {
        let (k, v) = p.trim().split_once('=')?;
        (k == name && !v.is_empty()).then_some(v)
    })
}

/// The fields of a form or of a query, in order and with those that repeat.
pub fn pairs(s: &[u8]) -> Vec<(String, String)> {
    url::form_urlencoded::parse(s).into_owned().collect()
}

/// `s` ready to go inside an address.
pub fn encode(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>().replace('+', "%20")
}

/// `value` when it is a path of this site, and `otherwise` when it could take the person elsewhere.
pub fn local_path(value: &str, otherwise: &str) -> String {
    let b = value.as_bytes();
    let good = b.first() == Some(&b'/') && !matches!(b.get(1), Some(b'/' | b'\\')) && b.len() <= 2000 && b.iter().all(|c| *c > b' ' && *c < 127 && *c != b'\\');
    if good { value.into() } else { otherwise.into() }
}
