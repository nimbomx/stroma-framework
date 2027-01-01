use std::collections::BTreeSet;

/// One piece of a page.
enum Bit<'a> {
    Open(String, Vec<(String, &'a str)>),
    Close(String),
    Text(&'a str),
}

/// What is inside these is not HTML.
const RAW: [&str; 4] = ["script", "style", "textarea", "title"];

fn bits(html: &str) -> Vec<Bit<'_>> {
    let (mut out, mut rest) = (vec![], html);
    while let Some(i) = rest.find('<') {
        if i > 0 {
            out.push(Bit::Text(&rest[..i]));
        }
        rest = &rest[i..];
        if let Some(r) = rest.strip_prefix("<!--") {
            rest = r.find("-->").map_or("", |e| &r[e + 3..]);
            continue;
        }
        let close = rest.starts_with("</");
        let inside = &rest[if close { 2 } else { 1 }..];
        if !inside.starts_with(|c: char| c.is_ascii_alphabetic() || c == '!') {
            out.push(Bit::Text("<"));
            rest = &rest[1..];
            continue;
        }
        let end = inside.find(|c: char| c.is_whitespace() || c == '>' || c == '/').unwrap_or(inside.len());
        let name = inside[..end].to_ascii_lowercase();
        let (attrs, after) = attributes(&inside[end..]);
        rest = after;
        if close {
            out.push(Bit::Close(name));
            continue;
        }
        let raw = RAW.contains(&name.as_str()).then(|| format!("</{name}"));
        out.push(Bit::Open(name, attrs));
        if let Some(mark) = raw {
            let at = rest.to_ascii_lowercase().find(&mark).unwrap_or(rest.len());
            out.push(Bit::Text(&rest[..at]));
            rest = &rest[at..];
        }
    }
    out.push(Bit::Text(rest));
    out
}

/// The attributes, and what comes after the `>`.
fn attributes(mut s: &str) -> (Vec<(String, &str)>, &str) {
    let mut out = vec![];
    loop {
        s = s.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        if s.is_empty() || s.starts_with('>') {
            return (out, s.get(1..).unwrap_or(""));
        }
        let end = s[1..].find(|c: char| c.is_whitespace() || matches!(c, '=' | '>' | '/')).map_or(s.len(), |i| i + 1);
        let name = s[..end].to_ascii_lowercase();
        s = s[end..].trim_start();
        let mut value = "";
        if let Some(r) = s.strip_prefix('=') {
            let r = r.trim_start();
            (value, s) = match r.chars().next() {
                Some(q @ ('"' | '\'')) => r[1..].split_once(q).unwrap_or((&r[1..], "")),
                _ => r.split_at(r.find(|c: char| c.is_whitespace() || c == '>').unwrap_or(r.len())),
            };
        }
        out.push((name, value));
    }
}

/// An element that needs a name: where its text starts to count, and what to say if it has none.
struct Named {
    tag: String,
    text: String,
    fault: String,
}

/// What is wrong in a page, for the tests of a project: nothing when the list is empty. It finds what can be known by reading the
/// HTML. It does not see colours, the order of the keyboard or whether a text makes sense.
///
/// ```
/// let bad = stroma::page::review(r#"<html><title>x</title><main><h1>x</h1><img src="/a.png"></main></html>"#);
/// assert!(bad.iter().any(|p| p.starts_with("A11")));
/// ```
pub fn review(html: &str) -> Vec<String> {
    let mut bad: Vec<String> = vec![];
    let (mut ids, mut refs, mut labels) = (BTreeSet::new(), vec![], BTreeSet::new());
    // The fields that no label contains, with their id...
    let mut fields: Vec<(String, String)> = vec![];
    let mut open: Vec<Named> = vec![];
    let (mut lang, mut title, mut about, mut canonical, mut hidden) = (false, String::new(), false, false, false);
    let (mut h1, mut last, mut mains, mut navs, mut unnamed, mut jump, mut nav_first) = (0, 0, 0, 0, 0, false, false);
    let mut raw = "";
    let all = bits(html);
    for b in &all {
        match b {
            Bit::Text(t) => {
                match raw {
                    "title" if title.is_empty() => title = t.trim().into(),
                    "json" if serde_json::from_str::<serde_json::Value>(t).is_err() => bad.push("E6: los datos de schema.org no son JSON válido".into()),
                    "script" => native(t, &mut bad),
                    "" => open.iter_mut().for_each(|n| n.text.push_str(t.trim())),
                    _ => {}
                }
                raw = "";
            }
            Bit::Close(name) => {
                if let Some(i) = open.iter().rposition(|n| n.tag == *name) {
                    let n = open.remove(i);
                    if n.text.is_empty() && !n.fault.is_empty() {
                        bad.push(n.fault);
                    }
                }
            }
            Bit::Open(name, attrs) => {
                let get = |k: &str| attrs.iter().find(|a| a.0 == k).map(|a| a.1.trim());
                let has = |k: &str| get(k).is_some_and(|v| !v.is_empty());
                let own = has("aria-label") || has("aria-labelledby") || has("title");
                let shown = || get("id").or(get("name")).or(get("href")).or(get("src")).or(get("class")).unwrap_or("").to_string();
                if let Some(id) = get("id")
                    && !ids.insert(id.to_string())
                {
                    bad.push(format!("A12: hay dos elementos con el id `{id}`"));
                }
                for k in ["for", "aria-labelledby", "aria-describedby", "aria-controls", "commandfor", "popovertarget", "list"] {
                    refs.extend(get(k).unwrap_or("").split_whitespace().map(|v| (k, v.to_string())));
                }
                for (k, v) in attrs.iter().filter(|a| a.0.starts_with("on")) {
                    native(v, &mut bad);
                    if k == "onclick" && !["a", "button", "input", "summary", "label"].contains(&name.as_str()) && !has("role") {
                        bad.push(format!("A7: un `{name}` hace de botón; usa `button`"));
                    }
                }
                if get("tabindex").and_then(|t| t.parse::<i32>().ok()).is_some_and(|t| t > 0) {
                    bad.push("A2: un `tabindex` mayor que cero cambia el orden del teclado".into());
                }
                match name.as_str() {
                    "html" => lang = has("lang"),
                    "title" => raw = "title",
                    "script" => {
                        raw = match get("type") {
                            Some("application/ld+json") => "json",
                            None | Some("" | "module" | "text/javascript") => "script",
                            _ => "other",
                        }
                    }
                    "style" | "textarea" => raw = "other",
                    "meta" => match get("name").unwrap_or("") {
                        "description" => about = has("content"),
                        "robots" => hidden |= get("content").is_some_and(|c| c.contains("noindex")),
                        "viewport" if get("content").is_some_and(|c| c.replace(' ', "").contains("user-scalable=no") || c.contains("maximum-scale")) => {
                            bad.push("A6: `viewport` no deja ampliar la página".into())
                        }
                        _ => {}
                    },
                    "link" if get("rel") == Some("canonical") => canonical = get("href").is_some_and(|h| h.starts_with("http")),
                    "main" => mains += 1,
                    "nav" => {
                        nav_first |= mains == 0;
                        navs += 1;
                        unnamed += usize::from(!own);
                    }
                    "img" => match get("alt") {
                        None => bad.push(format!("A11: la imagen `{}` no tiene `alt`", shown())),
                        Some(alt) => open.iter_mut().for_each(|n| n.text.push_str(alt)),
                    },
                    "iframe" if !own => bad.push("A11: un `iframe` no tiene `title`".into()),
                    "dialog" if !own => bad.push(format!("N1: el `dialog` `{}` no tiene nombre: usa `aria-labelledby`", shown())),
                    _ => {}
                }
                if name == "a" && get("href").is_some_and(|h| h.len() > 1 && h.starts_with('#')) && mains == 0 {
                    jump = true;
                    refs.push(("href", get("href").unwrap_or("")[1..].to_string()));
                }
                if let Some(n) = name.strip_prefix('h').and_then(|n| n.parse::<u8>().ok()).filter(|n| (1..=6).contains(n)) {
                    h1 += usize::from(n == 1);
                    if n > last + 1 && last > 0 {
                        bad.push(format!("A9: un `h{n}` sigue a un `h{last}`"));
                    }
                    last = n;
                    open.push(Named { tag: name.clone(), text: String::new(), fault: format!("A9: un `{name}` está vacío") });
                }
                let field = matches!(name.as_str(), "select" | "textarea")
                    || name == "input" && !matches!(get("type"), Some("hidden" | "submit" | "button" | "reset" | "image"));
                if field && !own && !open.iter().any(|n| n.tag == "label") {
                    fields.push((get("id").unwrap_or("").into(), shown()));
                }
                if name == "input" && get("type") == Some("image") && !has("alt") {
                    bad.push("A11: un botón de imagen no tiene `alt`".into());
                }
                let fault = match name.as_str() {
                    "button" | "summary" => format!("A3: el botón `{}` no tiene nombre", shown()),
                    "a" if get("href").is_some() => format!("A3: el enlace `{}` no tiene texto", shown()),
                    "label" => {
                        labels.extend(get("for").map(String::from));
                        "A3: una etiqueta está vacía".into()
                    }
                    _ => String::new(),
                };
                if !fault.is_empty() {
                    open.push(Named { tag: name.clone(), text: if own { "x".into() } else { String::new() }, fault });
                }
            }
        }
    }
    bad.extend(fields.into_iter().filter(|f| !labels.contains(&f.0)).map(|f| format!("A3: el campo `{}` no tiene etiqueta", f.1)));
    bad.extend(refs.into_iter().filter(|r| !ids.contains(&r.1)).map(|(k, v)| format!("A12: `{k}` nombra `{v}`, que no está en la página")));
    let mut must = |ok: bool, what: &str| {
        if !ok {
            bad.push(what.into());
        }
    };
    must(lang, "A8: `html` no dice su idioma en `lang`");
    must(h1 == 1, "A9: la página necesita un `h1`, y solo uno");
    must(mains == 1, "A10: la página necesita un `main`, y solo uno");
    must(!nav_first || jump, "A10: falta el enlace para saltar al contenido");
    must(navs < 2 || unnamed == 0, "A10: hay varios `nav`, y cada uno necesita su `aria-label`");
    must(!title.is_empty(), "E1: falta `title`");
    must(hidden || about, "E2: falta la descripción");
    must(hidden || canonical, "E3: falta `canonical`, con la dirección completa");
    bad
}

/// The windows of the browser that stop the page.
fn native(code: &str, bad: &mut Vec<String>) {
    for f in ["alert(", "confirm(", "prompt("] {
        let own = |i: usize| !code[..i].ends_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '$' | '.')) || code[..i].ends_with("window.");
        if code.match_indices(f).any(|(i, _)| own(i)) {
            bad.push(format!("N2: usa `dialog` en lugar de `{f})`"));
        }
    }
}
