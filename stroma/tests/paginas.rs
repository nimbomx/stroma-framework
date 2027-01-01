//! La cabeza de las páginas, lo que leen los robots, y la revisión.

use stroma::axum::http::HeaderMap;
use stroma::maud::html;
use stroma::page::{self, Article, Entry, Page, Robots, Site, review};
use stroma::ui::Theme;

fn sitio() -> Site {
    Site::new("Casa <b>", "https://casa.test/").style("/casa.css").image("/casa.png")
}

#[test]
fn la_cabeza_de_un_articulo_en_dos_idiomas() {
    let p = Page {
        title: "Café </script><script>alert(1)</script>",
        description: "Cómo \"hacerlo\".",
        path: "/en/coffee",
        lang: "en",
        image: "/imagenes/a.png",
        image_alt: "Una olla",
        article: Some(Article { published: 1_700_000_000, modified: 1_700_000_100, author: "Ana" }),
        translations: &[("es", "/cafe")],
        markdown: "/en/coffee.md",
        ..Page::default()
    };
    let out = sitio().sheet(&p, html! { header { nav { a href="/" { "Inicio" } } } main id=(page::CONTENT) { h1 { "Café" } } }).into_string();
    assert_eq!(review(&out), Vec::<String>::new());
    for parte in [
        r#"<html lang="en">"#,
        r##"<a class="skip" href="#contenido">Skip to content</a>"##,
        r#"<link rel="canonical" href="https://casa.test/en/coffee">"#,
        r#"hreflang="en" href="https://casa.test/en/coffee""#,
        r#"hreflang="es" href="https://casa.test/cafe""#,
        r#"hreflang="x-default" href="https://casa.test/cafe""#,
        r#"<meta property="og:image" content="https://casa.test/imagenes/a.png">"#,
        r#"<link rel="alternate" type="text/markdown" href="/en/coffee.md">"#,
        r#""datePublished":"2023-11-14T22:13:20Z""#,
        r#""dateModified":"2023-11-14T22:15:00Z""#,
        r#""name":"Ana""#,
    ] {
        assert!(out.contains(parte), "{parte}\n{out}");
    }
    // The title is text everywhere, also inside the data...
    assert!(!out.contains("<script>alert") && out.contains("Casa &lt;b&gt;"));
}

#[test]
fn una_pagina_oculta_no_se_ofrece_a_nadie() {
    let p = Page { title: "Tu cuenta", path: "/cuenta", hidden: true, ..Page::default() };
    let out = sitio().sheet(&p, html! { main id="contenido" { h1 { "Tu cuenta" } } }).into_string();
    assert!(out.contains("noindex") && !out.contains("canonical") && !out.contains("og:") && !out.contains("ld+json"));
    assert_eq!(review(&out), Vec::<String>::new());
}

#[test]
fn una_pagina_donde_se_escribe_deja_lugar_al_teclado() {
    let hoja = |typing| {
        sitio().sheet(&Page { title: "Conversación", hidden: true, typing, ..Page::default() }, html! { main id="contenido" { h1 { "Ana" } } }).into_string()
    };
    assert!(hoja(true).contains("initial-scale=1, interactive-widget=resizes-content") && !hoja(false).contains("interactive-widget"));
    assert_eq!(review(&hoja(true)), Vec::<String>::new());
}

#[test]
fn robots_mapa_y_llms() {
    let r = Robots::new("https://casa.test").private("/panel").text();
    assert!(r.starts_with("User-agent: *\nContent-Usage: train-ai=n\nDisallow: /panel\n\nUser-agent: GPTBot\nUser-agent: ClaudeBot\n"));
    assert!(r.contains("CCBot\nDisallow: /\n") && !r.contains("OAI-SearchBot") && r.ends_with("Sitemap: https://casa.test/sitemap.xml\n"));
    let r = Robots::new("https://casa.test").private("/panel").allow_training().text();
    assert_eq!(r, "User-agent: *\nDisallow: /panel\n\nSitemap: https://casa.test/sitemap.xml\n");

    let m = page::sitemap("https://casa.test", [("/a?b=1&c=2".to_string(), 0), ("/b".to_string(), 1_700_000_000)]);
    assert!(m.contains("<loc>https://casa.test/a?b=1&amp;c=2</loc></url>") && m.contains("/b</loc><lastmod>2023-11-14T22:13:20Z</lastmod>"));

    let uno = Entry { title: "Uno]\n# Otro".into(), url: "https://casa.test/uno.md".into(), about: "Qué es".into() };
    let l = page::llms("Casa", "Una casa.", &[("Artículos", vec![uno]), ("Nada", vec![])]);
    assert_eq!(l, "# Casa\n\n> Una casa.\n\n## Artículos\n\n- [Uno) # Otro](https://casa.test/uno.md): Qué es\n");
}

#[test]
fn quien_prefiere_markdown() {
    let pide = |a: &str| page::wants_markdown(&HeaderMap::from_iter([("accept".parse().unwrap(), a.parse().unwrap())]));
    assert!(pide("text/markdown, text/html, */*") && pide("text/html;q=0.8, text/markdown"));
    assert!(!pide("text/html,application/xhtml+xml,*/*;q=0.8") && !pide("*/*") && !pide("text/markdown;q=0, text/html") && !pide(""));
}

#[test]
fn la_revision_encuentra_lo_que_falta() {
    let mala = r##"<!doctype html><html><head><title></title><meta name=viewport content="width=device-width, user-scalable=no">
        <script type="application/ld+json">{mal}</script><script>if (confirm("¿Seguro?")) borra(); miconfirm(); d.prompt()</script></head><body>
        <!-- <main> --><nav><a href="/"><svg></svg></a></nav><nav></nav>
        <h1></h1><h3 id=a>Tres</h3><p id=a>1 < 2</p><img src="/x.png"><input name="q"><label for="nadie">Correo</label><select id="s"></select>
        <div onclick="x()">Ir</div><button><img src="y.png" alt=""></button><p tabindex="3">x</p><dialog id="d">Hola</dialog></body></html>"##;
    let codigos: std::collections::BTreeSet<String> = review(mala).iter().map(|p| p.split(':').next().unwrap().to_string()).collect();
    let todos = ["A10", "A11", "A12", "A2", "A3", "A6", "A7", "A8", "A9", "E1", "E2", "E3", "E6", "N1", "N2"];
    assert_eq!(codigos.iter().map(String::as_str).collect::<Vec<_>>(), todos);
    assert_eq!(review(mala).iter().filter(|p| p.starts_with("N2")).count(), 1);

    let buena = r##"<html lang="es"><head><title>x</title><meta name="robots" content="noindex"></head><body><main><h1>x</h1>
        <label>Correo <input name="correo"></label><label for="s">País</label><select id="s"></select><input type="hidden" name="k">
        <input type="search" aria-label="Buscar"><a href="/"><img src="l.png" alt="Inicio"></a><textarea aria-label="T"><b></textarea></main></body></html>"##;
    assert_eq!(review(buena), Vec::<String>::new());
}

#[test]
fn preguntar_antes_de_borrar() {
    let out = page::confirm("borrar-1", "Eliminar", "¿Eliminar «<b>»?", "No se puede deshacer.", "/borrar", &[("id", "1")]).into_string();
    assert!(out.contains("popovertarget=\"borrar-1\"") && out.contains("closedby=\"any\"") && out.contains("«&lt;b&gt;»"));
    assert!(out.contains(r#"<input type="hidden" name="id" value="1">"#) && Theme::default().css().contains("dialog"));
}
