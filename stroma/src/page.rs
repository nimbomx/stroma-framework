//! Pages that search engines, agents and people with a screen reader understand: the head, `robots.txt`, the map of the site,
//! `llms.txt`, dialogs without JavaScript, and `review`, which a test uses to find what a page lacks.
//!
//! The codes in the messages of `review`, such as `A11`, are the rules in `docs/accesibilidad.md`, `docs/nativo.md` and `docs/encontrar.md`.

use std::fmt::Write;

use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use maud::{DOCTYPE, Html, html};
use serde_json::json;

mod error;
mod review;
pub use error::error;
pub use review::review;

/// The id of the `main` of each page, where the first link of the page goes.
pub const CONTENT: &str = "contenido";

/// What every page of a site shares.
///
/// ```
/// use stroma::maud::html;
/// use stroma::page::{Page, Site, review};
/// let site = Site::new("Mi tienda", "https://tienda.test").style("/tienda.css");
/// let page = Page { title: "Tazas", description: "Tazas de barro hechas a mano en Oaxaca.", path: "/tazas", ..Page::default() };
/// let out = site.sheet(&page, html! { main id="contenido" { h1 { "Tazas" } } }).into_string();
/// assert!(out.contains(r#"<link rel="canonical" href="https://tienda.test/tazas">"#));
/// assert!(review(&out).is_empty());
/// ```
#[derive(Debug, Clone)]
pub struct Site {
    name: String,
    origin: String,
    lang: String,
    styles: Vec<String>,
    scripts: Vec<String>,
    image: String,
}

/// What is said of one page. Only `title` is always needed.
#[derive(Debug, Clone, Default)]
pub struct Page<'a> {
    /// What the page is, without the name of the site. Different on each page.
    pub title: &'a str,
    /// One or two sentences on what is in it. Search engines and chats show it.
    pub description: &'a str,
    /// Its only address, from `/`. The query goes too when it changes what the page has, as in `/blog?pagina=2`.
    pub path: &'a str,
    /// Its language, when it is not the one of the site.
    pub lang: &'a str,
    /// The image that is shown when someone shares the page. Without it, the one of the site.
    pub image: &'a str,
    /// What the image shows.
    pub image_alt: &'a str,
    /// For what someone wrote on a date: news, an article, a guide.
    pub article: Option<Article<'a>>,
    /// The same page in other languages: the code and the path of each one.
    pub translations: &'a [(&'a str, &'a str)],
    /// The path of its RSS.
    pub feed: &'a str,
    /// The path of the same page in Markdown.
    pub markdown: &'a str,
    /// Search engines do not keep it. For what is personal, results of a search, errors and drafts.
    pub hidden: bool,
    /// The page gets shorter when the keyboard of the phone opens, for a field stuck to the bottom, as in a conversation.
    /// Safari does not do it yet: read `visualViewport` there.
    pub typing: bool,
}

/// Who wrote it and when, in seconds. What it says must be seen on the page too.
#[derive(Debug, Clone, Default)]
pub struct Article<'a> {
    /// When it was published.
    pub published: i64,
    /// When what it says last changed. Zero is never.
    pub modified: i64,
    /// Who signs it.
    pub author: &'a str,
}

fn date(seconds: i64) -> String {
    jiff::Timestamp::from_second(seconds).unwrap_or_default().to_string()
}

impl Site {
    /// `origin` is the public address, such as `https://tienda.example`. In Spanish until `lang` says otherwise.
    pub fn new(name: &str, origin: &str) -> Self {
        Self { name: name.into(), origin: origin.trim_end_matches('/').into(), lang: "es".into(), styles: vec![], scripts: vec![], image: String::new() }
    }
    /// The code of its main language, such as `es` or `es-MX`.
    pub fn lang(mut self, code: &str) -> Self {
        self.lang = code.into();
        self
    }
    /// Adds a style sheet to every page.
    pub fn style(mut self, path: &str) -> Self {
        self.styles.push(path.into());
        self
    }
    /// Adds a script to every page. It runs when the page is already drawn.
    pub fn script(mut self, path: &str) -> Self {
        self.scripts.push(path.into());
        self
    }
    /// The image of the pages that do not have their own, of 1200 by 630 points.
    pub fn image(mut self, path: &str) -> Self {
        self.image = path.into();
        self
    }
    /// The complete address of a path. One that is already complete stays as it is.
    pub fn url(&self, path: &str) -> String {
        if path.starts_with("https://") || path.starts_with("http://") { path.into() } else { format!("{}{path}", self.origin) }
    }

    /// The whole document: the head, a link that jumps to the content, and `body`, which needs a `main` with the id `contenido`.
    pub fn sheet(&self, p: &Page, body: Html) -> Html {
        let lang = if p.lang.is_empty() { &self.lang } else { p.lang };
        let jump = if lang.starts_with("es") { "Saltar al contenido" } else { "Skip to content" };
        html! {
            (DOCTYPE)
            html lang=(lang) {
                head { (self.head(p)) }
                body { a class="skip" href={ "#" (CONTENT) } { (jump) } (body) }
            }
        }
    }

    /// Only what goes inside `head`, for a page that `sheet` does not fit.
    pub fn head(&self, p: &Page) -> Html {
        let lang = if p.lang.is_empty() { &self.lang } else { p.lang };
        let title = if p.title == self.name { p.title.to_string() } else { format!("{} · {}", p.title, self.name) };
        let image = if p.image.is_empty() { &self.image } else { p.image };
        let open = !p.hidden && !p.path.is_empty();
        let here = self.url(p.path);
        // Each language names all of them, itself too, or search engines ignore the list...
        let mut langs: Vec<(&str, String)> = vec![];
        if open && !p.translations.is_empty() {
            langs.push((lang, here.clone()));
            langs.extend(p.translations.iter().map(|(l, a)| (*l, self.url(a))));
            if let Some(main) = langs.iter().find(|l| l.0 == self.lang).map(|l| l.1.clone()) {
                langs.push(("x-default", main));
            }
        }
        html! {
            meta charset="utf-8";
            meta name="viewport" content=(if p.typing { "width=device-width, initial-scale=1, interactive-widget=resizes-content" } else { "width=device-width, initial-scale=1" });
            meta name="color-scheme" content="light dark";
            title { (title) }
            @if !p.description.is_empty() { meta name="description" content=(p.description); }
            @if p.hidden { meta name="robots" content="noindex"; }
            @for s in &self.styles { link rel="stylesheet" href=(s); }
            @for s in &self.scripts { script src=(s) defer {} }
            @if open {
                link rel="canonical" href=(here);
                @for (l, a) in &langs { link rel="alternate" hreflang=(l) href=(a); }
                meta property="og:type" content=(if p.article.is_some() { "article" } else { "website" });
                meta property="og:site_name" content=(self.name);
                meta property="og:title" content=(p.title);
                meta property="og:url" content=(here);
                @if !p.description.is_empty() { meta property="og:description" content=(p.description); }
                @if !image.is_empty() {
                    meta property="og:image" content=(self.url(image));
                    @if !p.image.is_empty() && !p.image_alt.is_empty() { meta property="og:image:alt" content=(p.image_alt); }
                }
                meta name="twitter:card" content=(if image.is_empty() { "summary" } else { "summary_large_image" });
                (self.data(p, lang, &here))
            }
            @if !p.feed.is_empty() { link rel="alternate" type="application/rss+xml" title=(title) href=(p.feed); }
            @if !p.markdown.is_empty() { link rel="alternate" type="text/markdown" href=(p.markdown); }
        }
    }

    /// The page as schema.org data. Only for the home, which gives the name of the site, and for articles.
    fn data(&self, p: &Page, lang: &str, here: &str) -> Html {
        let mut d = match &p.article {
            Some(a) => {
                let mut d = json!({ "@type": "Article", "headline": p.title, "url": here, "inLanguage": lang,
                    "datePublished": date(a.published), "publisher": { "@type": "Organization", "name": self.name, "url": self.url("/") } });
                if a.modified > a.published {
                    d["dateModified"] = date(a.modified).into();
                }
                if !a.author.is_empty() {
                    d["author"] = json!({ "@type": "Person", "name": a.author });
                }
                if !p.image.is_empty() {
                    d["image"] = self.url(p.image).into();
                }
                d
            }
            None if p.path == "/" => json!({ "@type": "WebSite", "name": self.name, "url": here, "inLanguage": lang }),
            None => return html! {},
        };
        d["@context"] = "https://schema.org".into();
        if !p.description.is_empty() {
            d["description"] = p.description.into();
        }
        // With `<` escaped, no text can close the element...
        html! { script type="application/ld+json" { (Html::from_already_escaped(d.to_string().replace('<', "\\u003c"))) } }
    }
}

/// The names that companies read to know if they may train models. The robots that search, or that come because a person asked, are others.
/// `Google-Extended` also decides if the Gemini app may use the site to answer: Google does not separate them.
const TRAINING: [&str; 6] = ["GPTBot", "ClaudeBot", "Google-Extended", "Applebot-Extended", "meta-externalagent", "CCBot"];

/// `robots.txt`: what no robot should visit, and where the map of the site is. It asks, it does not protect: a guard does that.
///
/// ```
/// use stroma::page::Robots;
/// let t = Robots::new("https://tienda.test").private("/panel").text();
/// assert!(t.contains("Disallow: /panel\n") && t.contains("train-ai=n"));
/// ```
#[derive(Debug, Clone)]
pub struct Robots {
    origin: String,
    private: Vec<String>,
    training: bool,
}

impl Robots {
    /// Everything is open for searching, and it asks not to train models with the site.
    pub fn new(origin: &str) -> Self {
        Self { origin: origin.trim_end_matches('/').into(), private: vec![], training: false }
    }
    /// Asks not to visit what starts with `path`. For a page that must not appear in a search use `Page::hidden` and not this, because a robot has to read it to know.
    pub fn private(mut self, path: &str) -> Self {
        self.private.push(path.into());
        self
    }
    /// Lets companies train models with the site.
    pub fn allow_training(mut self) -> Self {
        self.training = true;
        self
    }
    /// The file.
    pub fn text(&self) -> String {
        let mut out = String::from("User-agent: *\n");
        if !self.training {
            out.push_str("Content-Usage: train-ai=n\n");
        }
        if self.private.is_empty() {
            out.push_str("Disallow:\n");
        }
        for p in &self.private {
            let _ = writeln!(out, "Disallow: {p}");
        }
        if !self.training {
            out.push('\n');
            for r in TRAINING {
                let _ = writeln!(out, "User-agent: {r}");
            }
            out.push_str("Disallow: /\n");
        }
        let _ = write!(out, "\nSitemap: {}/sitemap.xml\n", self.origin);
        out
    }
}

impl IntoResponse for Robots {
    fn into_response(self) -> Response {
        file("text/plain", self.text())
    }
}

/// A text for other programs, which may keep it for five minutes.
pub fn file(kind: &str, text: String) -> Response {
    ([("content-type", format!("{kind}; charset=utf-8")), ("cache-control", "public, max-age=300".into())], text).into_response()
}

/// Text for XML. It leaves out the control characters, which XML does not allow even escaped.
pub fn xml(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\u{fffe}' | '\u{ffff}' => {}
            c if c.is_control() && c != '\t' && c != '\n' => {}
            c => out.push(c),
        }
    }
    out
}

/// `sitemap.xml`: each path with the second in which what it says last changed, or zero when nobody knows. Up to 50,000.
pub fn sitemap(origin: &str, pages: impl IntoIterator<Item = (String, i64)>) -> String {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n");
    for (path, changed) in pages.into_iter().take(50_000) {
        let _ = write!(out, "<url><loc>{}</loc>", xml(&format!("{}{path}", origin.trim_end_matches('/'))));
        if changed > 0 {
            let _ = write!(out, "<lastmod>{}</lastmod>", date(changed));
        }
        out.push_str("</url>\n");
    }
    out.push_str("</urlset>\n");
    out
}

/// One line of `llms.txt`.
#[derive(Debug, Clone, Default)]
pub struct Entry {
    /// What it is called.
    pub title: String,
    /// Its complete address.
    pub url: String,
    /// What is in it.
    pub about: String,
}

/// `llms.txt`: the name of the site, what it is, and the pages of each section, in Markdown.
pub fn llms(name: &str, about: &str, sections: &[(&str, Vec<Entry>)]) -> String {
    let line = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").replace('[', "(").replace(']', ")");
    let mut out = format!("# {}\n", line(name));
    if !about.is_empty() {
        let _ = write!(out, "\n> {}\n", line(about));
    }
    for (title, entries) in sections.iter().filter(|s| !s.1.is_empty()) {
        let _ = write!(out, "\n## {}\n\n", line(title));
        for e in entries {
            let _ = write!(out, "- [{}]({})", line(&e.title), e.url);
            if !e.about.is_empty() {
                let _ = write!(out, ": {}", line(&e.about));
            }
            out.push('\n');
        }
    }
    out
}

/// Whether who asks prefers Markdown to HTML, as some agents do. The answer needs `Vary: Accept`, so that nobody else receives what was kept for them.
pub fn wants_markdown(h: &HeaderMap) -> bool {
    let accept = h.get(header::ACCEPT).and_then(|v| v.to_str().ok()).unwrap_or("");
    let at = |kind: &str| {
        accept.split(',').find_map(|part| {
            let mut bits = part.split(';').map(str::trim);
            let is = bits.next()?.eq_ignore_ascii_case(kind);
            is.then(|| bits.find_map(|b| b.strip_prefix("q=")).and_then(|q| q.parse::<f32>().ok()).unwrap_or(1.0))
        })
    };
    at("text/markdown").is_some_and(|m| m > 0.0 && m >= at("text/html").unwrap_or(0.0))
}

/// A button that opens a window over the page, and the window. It uses the `dialog` of the browser, without JavaScript, and in one
/// that does not know `command` yet it opens as a `popover`. `id` is unique on the page and `body` has what goes under the title.
///
/// ```
/// use stroma::{maud::html, page};
/// let form = html! { form method="post" action="/fotos/7/eliminar" { button class="primary" { "Eliminar la foto" } } };
/// let out = page::dialog("eliminar-7", "Eliminar", "¿Eliminar la foto?", form).into_string();
/// assert!(out.contains(r#"command="show-modal""#));
/// ```
pub fn dialog(id: &str, button: &str, title: &str, body: Html) -> Html {
    html! {
        button type="button" class="ghost" commandfor=(id) command="show-modal" popovertarget=(id) aria-haspopup="dialog" { (button) }
        dialog id=(id) popover closedby="any" aria-labelledby={ (id) "-titulo" } {
            h2 id={ (id) "-titulo" } { (title) }
            (body)
        }
    }
}

/// The button that closes the window `id` without doing anything. It has the focus when the window opens, so that Enter does no harm.
pub fn dismiss(id: &str, text: &str) -> Html {
    html! { button type="button" autofocus commandfor=(id) command="close" popovertarget=(id) popovertargetaction="hide" { (text) } }
}

/// A `dialog` that asks before something that cannot be undone, instead of `confirm()`. `fields` are the hidden data of the form.
pub fn confirm(id: &str, button: &str, question: &str, detail: &str, action: &str, fields: &[(&str, &str)]) -> Html {
    dialog(
        id,
        button,
        question,
        html! {
            @if !detail.is_empty() { p { (detail) } }
            form method="post" action=(action) {
                @for (k, v) in fields { input type="hidden" name=(k) value=(v); }
                div class="actions" { button class="primary" { (button) } (dismiss(id, "Cancelar")) }
            }
        },
    )
}
