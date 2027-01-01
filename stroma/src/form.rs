//! What a person sent in an HTML form, kept so the page can show it again next to what is wrong.

use axum::body::Bytes;
use axum::extract::{FromRequest, Request};
use axum::http::{Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::{FieldError, Problem, http};

/// The bytes of a form: the body, or the query of a `GET`.
pub(crate) async fn body<S: Send + Sync>(r: Request, s: &S) -> Result<Bytes, Problem> {
    if matches!(*r.method(), Method::GET | Method::HEAD) {
        return Ok(Bytes::copy_from_slice(r.uri().query().unwrap_or_default().as_bytes()));
    }
    let kind = http::head(r.headers(), header::CONTENT_TYPE.as_str()).and_then(|k| k.split(';').next()).unwrap_or_default();
    if !kind.trim().eq_ignore_ascii_case("application/x-www-form-urlencoded") {
        return Err(Problem::new(415, "Manda el formulario con `Content-Type: application/x-www-form-urlencoded`."));
    }
    Bytes::from_request(r, s).await.map_err(|e| http::body_problem(e.status()))
}

/// Reads a form, and says which field did not fit.
pub(crate) fn read<T: DeserializeOwned>(body: &[u8]) -> Result<T, Problem> {
    let from = serde_html_form::Deserializer::from_bytes(body);
    serde_path_to_error::deserialize(from).map_err(|e| {
        let why = e.inner().to_string();
        let missing = why.strip_prefix("missing field `").and_then(|w| w.split('`').next());
        let path = e.path().to_string();
        match missing {
            Some(field) => wrong(field, "es obligatorio"),
            // Its own path is a dot when no field is to blame...
            None if path != "." => wrong(path.split(['.', '[']).next().unwrap_or(&path), "tiene un valor que no sirve"),
            None => Problem::new(422, format!("El formulario no se entiende: {why}.")),
        }
    })
}

fn wrong(field: &str, message: &str) -> Problem {
    Problem::fields(vec![FieldError { field: field.into(), message: message.into() }])
}

/// A form with what the person wrote and what was wrong with it. Ask for it with `#[form] sent: Sent<T>`.
///
/// One function draws the page in the three cases: empty with `Sent::default()`, with what is saved with `Sent::of(&value)`,
/// and with what they sent, when [`Sent::finish`] calls it again.
///
/// ```
/// use stroma::Sent;
/// use stroma::maud::html;
/// #[derive(stroma::serde::Serialize)]
/// #[serde(crate = "stroma::serde")]
/// struct Class { name: &'static str, days: Vec<&'static str> }
/// let sent = Sent::of(&Class { name: "Yoga", days: vec!["lunes", "jueves"] });
/// let out = html! { input name="name" value=(sent.text("name")); input type="checkbox" checked[sent.has("days", "jueves")]; };
/// assert_eq!(out.into_string(), r#"<input name="name" value="Yoga"><input type="checkbox" checked>"#);
/// ```
#[derive(Clone)]
pub struct Sent<T> {
    value: Option<T>,
    fields: Vec<(String, String)>,
    problem: Option<Problem>,
}

// What they wrote may be a password, so only the names are shown...
impl<T> std::fmt::Debug for Sent<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<_> = self.fields.iter().map(|f| &f.0).collect();
        f.debug_struct("Sent").field("fields", &names).field("problem", &self.problem).finish_non_exhaustive()
    }
}

/// An empty form.
impl<T> Default for Sent<T> {
    fn default() -> Self {
        Self { value: None, fields: vec![], problem: None }
    }
}

impl<T: Serialize> Sent<T> {
    /// The form with what is already saved, to change it. A value that does not fit in a form leaves it empty.
    pub fn of(value: &T) -> Self {
        let body = serde_html_form::to_string(value).unwrap_or_else(|e| {
            tracing::error!("un dato no cabe en un formulario: {e}");
            String::new()
        });
        Self { value: None, fields: http::pairs(body.as_bytes()), problem: None }
    }
}

impl<T> Sent<T> {
    /// What the field has, or nothing. Do not write a password back to the page.
    pub fn text(&self, field: &str) -> &str {
        self.fields.iter().find(|f| f.0 == field).map_or("", |f| &f.1)
    }

    /// Everything that was sent with that name.
    pub fn all<'a, 'b>(&'a self, field: &'b str) -> impl Iterator<Item = &'a str> + use<'a, 'b, T> {
        self.fields.iter().filter(move |f| f.0 == field).map(|f| f.1.as_str())
    }

    /// Whether that option was chosen, for a checkbox, a radio or an `option`.
    pub fn has(&self, field: &str, value: &str) -> bool {
        self.all(field).any(|v| v == value)
    }

    /// What is wrong with the field.
    pub fn error(&self, field: &str) -> Option<&str> {
        self.problem.as_ref()?.errors.iter().find(|e| e.field == field).map(|e| e.message.as_str())
    }

    /// Why it was not saved, for the top of the form.
    pub fn problem(&self) -> Option<&Problem> {
        self.problem.as_ref()
    }

    #[doc(hidden)]
    pub fn checked(mut self, rules: impl FnOnce(&T) -> Result<(), Problem>) -> Self {
        if let Some(Err(p)) = self.value.as_ref().map(rules) {
            (self.value, self.problem) = (None, Some(p));
        }
        self
    }

    /// Saves and sends the person to the path that `save` answers. If something they can correct is wrong, `again` draws the
    /// page with what they wrote, and it goes with the status of the problem.
    ///
    /// They can correct a 400, a 409 and a 422. Anything else, such as a 403 or a failure of the database, is the answer itself.
    pub async fn finish<P, E, Saving, Page, Drawing>(mut self, save: impl FnOnce(T) -> Saving, again: impl FnOnce(Self) -> Drawing) -> Response
    where
        P: AsRef<str>,
        Problem: From<E>,
        Saving: Future<Output = Result<P, E>>,
        Page: IntoResponse,
        Drawing: Future<Output = Page>,
    {
        if let Some(value) = self.value.take() {
            match save(value).await.map_err(Problem::from) {
                Ok(to) => return http::see_other(to.as_ref()),
                Err(p) => self.problem = Some(p),
            }
        }
        let problem = self.problem.get_or_insert_with(|| Problem::new(422, "Datos no válidos")).clone();
        if !matches!(problem.status, 400 | 409 | 422) {
            return problem.into_response();
        }
        let mut page = again(self).await.into_response();
        if page.status() == StatusCode::OK {
            *page.status_mut() = StatusCode::from_u16(problem.status).unwrap_or(StatusCode::UNPROCESSABLE_ENTITY);
        }
        page
    }
}

impl<S: Send + Sync, T: DeserializeOwned> FromRequest<S> for Sent<T> {
    type Rejection = Problem;
    async fn from_request(r: Request, s: &S) -> Result<Self, Problem> {
        let body = body(r, s).await?;
        let fields = http::pairs(&body);
        Ok(match read(&body) {
            Ok(value) => Self { value: Some(value), fields, problem: None },
            Err(problem) => Self { value: None, fields, problem: Some(problem) },
        })
    }
}
