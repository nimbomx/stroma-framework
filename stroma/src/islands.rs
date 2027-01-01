//! Islands: the part of a page that needs JavaScript, written with Solid or another library, inside a page that the server draws.
//!
//! A page without islands asks for no JavaScript. Stroma knows no library: it opens files that export `mount(el, data)`,
//! which `vite build` leaves in a folder. See `docs/islas.md`.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock, RwLockReadGuard};
use std::time::SystemTime;

use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use maud::{Html, html};
use serde::Serialize;
use serde_json::Value;

use crate::api;

/// When the browser brings the code of an island.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum When {
    /// As soon as the page opens. For what the person came to use.
    Load,
    /// When the browser has finished with the page.
    Idle,
    /// When the person gets near it. If they never do, it is never asked for.
    #[default]
    Visible,
}

/// What the page needs to know of one island.
#[derive(Debug, Default)]
struct Island {
    file: String,
    parts: Vec<String>,
    styles: Vec<String>,
}

#[derive(Default)]
struct Built {
    made: Option<SystemTime>,
    files: HashMap<String, Bytes>,
    islands: HashMap<String, Island>,
}

struct Inner {
    folder: PathBuf,
    at: String,
    built: RwLock<Built>,
}

/// The islands of a project, and the module that serves their files. Mount it on `/islas`.
///
/// ```
/// use stroma::islands::{Islands, When};
/// use stroma::maud::html;
/// let islands = Islands::open("islas/dist");
/// // Without its file, what the server drew is what there is...
/// let out = islands.show("Carrito", &[1, 2], When::Load, html! { p { "2 cosas" } });
/// assert_eq!(out.into_string(), "<p>2 cosas</p>");
/// ```
#[derive(Clone)]
pub struct Islands(Arc<Inner>);

const MANIFEST: &str = "manifest.json";

impl Islands {
    /// Reads what `vite build` left in `folder`. If there is nothing, pages keep what the server draws and the log says it.
    ///
    /// In a program compiled for development it reads the folder again after each build.
    pub fn open(folder: impl Into<PathBuf>) -> Self {
        let folder = folder.into();
        let built = read(&folder).unwrap_or_else(|why| {
            tracing::warn!("sin islas en {}: {why}. Corre `npm run build` en su carpeta", folder.display());
            Built::default()
        });
        Self(Arc::new(Inner { folder, at: "/islas".into(), built: RwLock::new(built) }))
    }

    /// Where you mount it, if it is not `/islas`. Say it before you clone it.
    pub fn at(self, path: &str) -> Self {
        let built = std::mem::take(&mut *self.0.built.write().unwrap_or_else(|e| e.into_inner()));
        Self(Arc::new(Inner { folder: self.0.folder.clone(), at: path.trim_end_matches('/').into(), built: RwLock::new(built) }))
    }

    /// The names of the islands that are built, in order.
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.built().islands.keys().cloned().collect();
        names.sort();
        names
    }

    /// The place of the island `name`, which gets `data` as its properties. The person can read `data`: put no secrets in it.
    ///
    /// `before` is what the server draws, and what stays without JavaScript. Search engines and agents read it. Give it the same
    /// height as the island, so the page does not jump when it opens.
    pub fn show(&self, name: &str, data: &impl Serialize, when: When, before: Html) -> Html {
        let built = self.built();
        let (Some(island), Ok(data)) = (built.islands.get(name), serde_json::to_string(data)) else {
            tracing::debug!("la isla {name} no está construida, o sus datos no caben en JSON");
            return before;
        };
        let at = &self.0.at;
        let word = match when {
            When::Load => "load",
            When::Idle => "idle",
            When::Visible => "visible",
        };
        html! {
            @for s in &island.styles { link rel="stylesheet" href={ (at) "/" (s) }; }
            // Without this the browser learns of each part only after reading the one before...
            @if when == When::Load { @for p in std::iter::once(&island.file).chain(&island.parts) { link rel="modulepreload" href={ (at) "/" (p) }; } }
            script type="module" src={ (at) "/islas.js" } {}
            stroma-island data-src={ (at) "/" (island.file) } data-when=(word) data-data=(data) { (before) }
        }
    }

    fn built(&self) -> RwLockReadGuard<'_, Built> {
        if cfg!(debug_assertions) {
            let made = made(&self.0.folder);
            let old = self.0.built.read().unwrap_or_else(|e| e.into_inner()).made != made;
            // In the middle of a build there is no manifest yet, so what was there stays...
            if old && let Ok(new) = read(&self.0.folder) {
                *self.0.built.write().unwrap_or_else(|e| e.into_inner()) = new;
            }
        }
        self.0.built.read().unwrap_or_else(|e| e.into_inner())
    }
}

fn made(folder: &Path) -> Option<SystemTime> {
    fs::metadata(folder.join(MANIFEST)).and_then(|m| m.modified()).ok()
}

fn read(folder: &Path) -> Result<Built, String> {
    let made = made(folder);
    let mut files = HashMap::new();
    for entry in fs::read_dir(folder).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.path().is_file() {
            files.insert(entry.file_name().to_string_lossy().into_owned(), Bytes::from(fs::read(entry.path()).map_err(|e| e.to_string())?));
        }
    }
    let manifest: HashMap<String, Value> = serde_json::from_slice(files.get(MANIFEST).ok_or("falta manifest.json")?).map_err(|e| e.to_string())?;
    let mut islands = HashMap::new();
    for entry in manifest.values().filter(|e| e["isEntry"] == true) {
        let mut island = Island::default();
        follow(&manifest, entry, &mut island);
        // The first one is the island, and the others are what it shares with the rest.
        if !island.parts.is_empty() {
            island.file = island.parts.remove(0);
            islands.insert(text(&entry["name"]).to_owned(), island);
        }
    }
    Ok(Built { made, files, islands })
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

/// Everything that a file brings with it, once each.
fn follow(manifest: &HashMap<String, Value>, entry: &Value, island: &mut Island) {
    let file = text(&entry["file"]).to_owned();
    if file.is_empty() || island.parts.contains(&file) {
        return;
    }
    island.parts.push(file);
    let list = |name: &str| entry[name].as_array().into_iter().flatten().map(text);
    for s in list("css") {
        if !island.styles.iter().any(|x| x == s) {
            island.styles.push(s.into());
        }
    }
    for other in list("imports").filter_map(|i| manifest.get(i)) {
        follow(manifest, other, island);
    }
}

#[api]
impl Islands {
    #[get("/{archivo}")]
    async fn archivo(&self, archivo: String, #[extract] h: HeaderMap) -> Response {
        if archivo == "islas.js" {
            return ([("content-type", "text/javascript; charset=utf-8"), ("cache-control", "public, max-age=300")], include_str!("islands.js"))
                .into_response();
        }
        let kind = match archivo.rsplit_once('.') {
            Some((_, "js")) => "text/javascript; charset=utf-8",
            Some((_, "css")) => "text/css; charset=utf-8",
            _ => return StatusCode::NOT_FOUND.into_response(),
        };
        let built = self.built();
        let Some(plain) = built.files.get(&archivo) else { return StatusCode::NOT_FOUND.into_response() };
        // Its name has the mark of what is in it, so it never changes...
        let fixed = [
            ("content-type", kind),
            ("cache-control", "public, max-age=31536000, immutable"),
            ("vary", "accept-encoding"),
            ("x-content-type-options", "nosniff"),
        ];
        let gzip = h.get("accept-encoding").and_then(|v| v.to_str().ok()).is_some_and(|v| v.contains("gzip"));
        match built.files.get(&format!("{archivo}.gz")) {
            Some(small) if gzip => (fixed, [("content-encoding", "gzip")], small.clone()).into_response(),
            _ => (fixed, plain.clone()).into_response(),
        }
    }
}
