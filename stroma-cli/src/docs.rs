//! `stroma docs paginar una lista`: finds the section that answers, so that nobody reads a whole guide to find it.

use std::collections::HashSet;

use crate::guides;

/// A line under a title with other words that people use for the same thing.
pub const MARK: &str = "<!-- busca:";

/// How many other sections it names.
const OTHERS: usize = 5;

/// Words that say nothing about the subject.
const EMPTY: &[&str] = &[
    "a", "al", "algo", "como", "con", "cual", "cuando", "de", "del", "do", "el", "en", "es", "how", "i", "in", "la", "las", "lo", "los", "me", "mi", "no", "o",
    "of", "para", "por", "puedo", "que", "quiero", "se", "si", "sin", "son", "su", "the", "to", "un", "una", "uno", "unos", "y",
];

/// One part of a guide, from a `##` to the next.
struct Section {
    guide: &'static str,
    slug: String,
    /// The words of its title and of its `busca` line, the ones of the guide, and the ones of the text.
    heads: HashSet<String>,
    about: HashSet<String>,
    body: HashSet<String>,
    text: String,
}

impl Section {
    fn new(guide: &'static str, title: &str, lines: &[&str]) -> Self {
        let head = lines.first().map_or("", |l| l.trim_start_matches('#').trim());
        let more = lines.iter().find_map(|l| l.strip_prefix(MARK)).unwrap_or("");
        let text = guides::shown(&lines.join("\n")).trim().to_string();
        let slug = if lines.first().is_some_and(|l| l.starts_with("## ")) { words(head).join("-") } else { String::new() };
        let set = |s: &str| words(s).into_iter().collect();
        Self { guide, slug, heads: set(&format!("{head} {more}")), about: set(&format!("{guide} {title}")), body: set(&text), text }
    }
    fn address(&self) -> String {
        if self.slug.is_empty() { self.guide.into() } else { format!("{}#{}", self.guide, self.slug) }
    }
}

/// Lower case and without accents, cut at everything that is not a letter or a number.
fn words(s: &str) -> Vec<String> {
    let plain: String = s
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' => 'a',
            'é' => 'e',
            'í' => 'i',
            'ó' => 'o',
            'ú' | 'ü' => 'u',
            'ñ' => 'n',
            c => c,
        })
        .collect();
    plain.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
}

fn sections() -> Vec<Section> {
    let mut out = vec![];
    for (guide, text) in guides::texts() {
        let title = text.lines().next().unwrap_or("").trim_start_matches("# ");
        let (mut lines, mut code) = (vec![], false);
        for l in text.lines() {
            code ^= l.starts_with("```");
            if !code && l.starts_with("## ") {
                out.push(Section::new(guide, title, &lines));
                lines.clear();
            }
            lines.push(l);
        }
        out.push(Section::new(guide, title, &lines));
    }
    out
}

/// 2 when the word is there, 1 when another one starts like it, and 0 otherwise.
fn near(all: &HashSet<String>, word: &str) -> usize {
    if all.contains(word) {
        return 2;
    }
    // `paginar` also finds `paginación`...
    let n = word.chars().count();
    let stem: String = word
        .chars()
        .take(if n >= 7 {
            n - 2
        } else if n >= 5 {
            n - 1
        } else {
            n
        })
        .collect();
    usize::from(all.iter().any(|w| w.starts_with(&stem)))
}

/// The best sections first. A rare word counts more than a common one, and it counts more to have several of them.
fn ranked<'a>(all: &'a [Section], asked: &str) -> Vec<&'a Section> {
    let mut asks = words(asked);
    asks.retain(|w| !EMPTY.contains(&w.as_str()));
    asks.sort();
    asks.dedup();
    let mut score = vec![(0, 0); all.len()];
    for w in &asks {
        let own: Vec<usize> = all.iter().map(|s| near(&s.heads, w) * 10 + near(&s.about, w) * 4 + near(&s.body, w)).collect();
        let found = own.iter().filter(|p| **p > 0).count();
        let rare = if found * 20 < all.len() {
            3
        } else if found * 5 < all.len() {
            2
        } else {
            1
        };
        for (s, p) in score.iter_mut().zip(own).filter(|(_, p)| *p > 0) {
            *s = (s.0 + p * rare, s.1 + 1);
        }
    }
    let mut best: Vec<(usize, &Section)> = score.iter().map(|(p, hits)| p * hits).zip(all).filter(|(p, _)| *p > 0).collect();
    best.sort_by_key(|(p, _)| std::cmp::Reverse(*p));
    best.into_iter().map(|(_, s)| s).collect()
}

/// The section that answers best, whole, and where else to look. `datos#una-transaccion` opens that one.
pub fn find(asked: &str) -> Result<String, String> {
    let all = sections();
    let whole = |s: &Section| format!("docs/{}.md\n\n{}", s.guide, s.text);
    if let Some(s) = all.iter().find(|s| !s.slug.is_empty() && s.address() == asked.trim()) {
        return Ok(whole(s));
    }
    let best = ranked(&all, asked);
    let Some((first, others)) = best.split_first() else {
        return Err(format!("No encontré nada sobre «{asked}». Prueba con otras palabras, o corre `stroma guide` para ver todas las guías."));
    };
    let mut out = whole(first);
    if !others.is_empty() {
        out += "\n\nTambién, con `stroma docs DIRECCION`:\n\n";
        out.extend(others.iter().take(OTHERS).map(|s| format!("  {}\n", s.address())));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_pregunta_llega_a_su_seccion() {
        for (asked, wanted) in [
            ("paginar una lista", "datos#paginar-una-lista"),
            ("cursor pagination", "datos#paginar-una-lista"),
            ("n+1 eager loading", "datos#leer-relaciones-sin-una-consulta-por-fila"),
            ("webhook signature", "servicios#recibir-avisos-firmados-de-otra-empresa"),
            ("pago de stripe no abre", "servicios#mandar-a-la-persona-a-pagar"),
            ("connect google calendar refresh token", "servicios#pedir-permiso-para-usar-la-cuenta-de-la-persona"),
            ("cors preflight", "peticiones#permitir-que-otro-sitio-llame-a-tu-api"),
            ("idempotency key", "colas#que-un-cobro-no-se-haga-dos-veces"),
            ("social login google", "cuentas#entrar-con-la-cuenta-de-otro-servicio"),
            ("mover el reloj", "pruebas#mover-el-reloj"),
            ("future cannot be sent between threads", "errores#el-futuro-no-es-send"),
            ("copias de seguridad", "operacion#copias-de-la-base"),
            ("quién está conectado", "tiempo-real#decir-quien-esta-en-la-sala"),
            ("prompt injection", "ia#que-un-texto-ajeno-no-de-ordenes"),
            ("qué componente uso para una tabla", "../islas#que-necesito-que-uso"),
            ("lista de muchos registros lenta", "../islas#listas"),
            ("large list re-render", "../islas#listas"),
            ("server side rendering", "../islas#que-necesito-que-uso"),
            ("typescript types", "../islas#de-la-base-a-la-isla-y-en-vivo"),
            ("compartir un carrito entre componentes", "../islas#compartir-datos-entre-dos-islas"),
        ] {
            let all = sections();
            assert_eq!(ranked(&all, asked)[0].address(), wanted.strip_prefix("../").map_or(format!("a-fondo/{wanted}"), String::from), "«{asked}»");
        }
    }

    #[test]
    fn una_direccion_abre_su_seccion_y_lo_desconocido_lo_dice() {
        let s = find("datos#una-transaccion").unwrap();
        assert!(s.starts_with("docs/datos.md\n\n## Una transacción") && !s.contains("También, con") && !s.contains(MARK));
        assert!(find("zzzz").unwrap_err().contains("No encontré nada"));
    }
}
