//! The page of an error for a project that has not drawn its own: the number of the error, with a heart in place of each zero, held
//! by a tissue of code.

use std::fmt::Write;

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use maud::{DOCTYPE, Html, html};

use crate::Problem;

const COLS: usize = 76;
const ROWS: usize = 20;
/// A digit is 5 by 7 points, and each point takes 3 letters in each of 2 lines, because a letter is taller than it is wide.
const DIGITS: [[u8; 7]; 10] = [
    [14, 17, 17, 17, 17, 17, 14],
    [4, 12, 4, 4, 4, 4, 14],
    [14, 17, 1, 6, 8, 16, 31],
    [30, 1, 1, 14, 1, 1, 30],
    [18, 18, 18, 31, 2, 2, 2],
    [31, 16, 16, 30, 1, 1, 30],
    [14, 16, 16, 30, 17, 17, 14],
    [31, 1, 2, 4, 4, 8, 8],
    [14, 17, 17, 14, 17, 17, 14],
    [14, 17, 17, 15, 1, 1, 14],
];
/// The letters of the drawing, in their order.
const CODE: &str = r#"App::new("Tienda").mount("/",Inicio).mount("/tazas",Tazas.guard(puerta)).docs();#[api]impl Tazas{#[get("/{id}")]async fn ver(&self,id:i64)->Result<Taza,Fallo>{self.reglas.una(id).await}#[get("/")]async fn todas(&self)->Vec<Taza>{self.reglas.todas().await}}"#;

const STYLE: &str = "
  :root { color-scheme: light dark; --ground: light-dark(#fff, #0a0a0a); --text: light-dark(#18181b, #f4f4f5); --muted: light-dark(#52525b, #a1a1aa); --tissue: light-dark(#c4c4c9, #3f3f46); --heart: #dc1f3a; }
  * { box-sizing: border-box; }
  body { min-height: 100dvh; margin: 0; display: grid; place-content: center; padding: 24px; background: var(--ground); color: var(--text); font: 16px/1.5 system-ui, -apple-system, \"Segoe UI\", sans-serif; }
  pre { margin: 0 0 32px; color: var(--tissue); font: clamp(6px, calc((100vw - 48px) / 46), 14px)/1.1 ui-monospace, Menlo, Consolas, \"DejaVu Sans Mono\", monospace; user-select: none; }
  pre b { color: var(--text); }
  pre i { color: var(--heart); font-style: normal; font-weight: 700; }
  h1 { margin: 0 0 4px; font-size: 24px; line-height: 1.3; letter-spacing: -.01em; }
  p, ul { margin: 0 0 24px; color: var(--muted); overflow-wrap: anywhere; }
  a { color: var(--text); text-decoration-color: var(--heart); text-decoration-thickness: 2px; text-underline-offset: 4px; }
  :focus-visible { outline: 2px solid var(--heart); outline-offset: 4px; }
  footer { margin-top: 24px; color: var(--muted); font-size: 14px; }
  footer svg { width: 13px; height: 12px; margin-right: 6px; fill: var(--heart); }
";

/// What a point of the drawing is.
#[derive(Clone, Copy, PartialEq)]
enum Ink {
    None,
    Tissue,
    Digit,
    Heart,
}

/// Whether the point is inside of the heart. `x` and `y` go from -1 to 1.
fn heart(x: f64, y: f64) -> bool {
    let (x, y) = (x * 1.15, 0.12 - y * 1.12);
    (x * x + y * y - 1.0).powi(3) < x * x * y * y * y
}

/// The number as text, with its colours.
fn drawing(status: u16) -> String {
    let digits: Vec<usize> = status.to_string().bytes().map(|b| usize::from(b - b'0')).collect();
    let solid = |col: usize, row: usize| -> Ink {
        let (Some(c), Some(r)) = (col.checked_sub(8), row.checked_sub(3)) else { return Ink::None };
        let Some(&digit) = digits.get(c / 22) else { return Ink::None };
        let c = c % 22;
        if digit == 0 {
            #[allow(clippy::cast_precision_loss)]
            let (x, y) = ((c as f64 - 7.5) / 9.5, (r as f64 - 6.5) / 7.2);
            return if heart(x, y) { Ink::Heart } else { Ink::None };
        }
        if r < 14 && c < 15 && DIGITS[digit][r / 2] >> (4 - c / 3) & 1 == 1 { Ink::Digit } else { Ink::None }
    };
    // Xorshift: always the same drawing...
    let mut seed = 0x5f37_59df_u32;
    let mut letters = CODE.chars().cycle();
    let (mut out, mut last) = (String::with_capacity(4096), Ink::None);
    let close = |i| match i {
        Ink::Digit => "</b>",
        Ink::Heart => "</i>",
        _ => "",
    };
    for row in 0..ROWS {
        for col in 0..COLS {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            // The tissue is thick in the middle and comes apart at the edges...
            let edge = (row.min(ROWS - 1 - row) * 9).min(col.min(COLS - 1 - col) * 4);
            let ink = match solid(col, row) {
                Ink::None if (seed >> 8) as usize % 100 < 12 + edge => Ink::Tissue,
                i => i,
            };
            if ink != last {
                out += close(last);
                out += match ink {
                    Ink::Digit => "<b>",
                    Ink::Heart => "<i>",
                    _ => "",
                };
                last = ink;
            }
            match letters.next().filter(|_| ink != Ink::None) {
                Some('<') => out += "&lt;",
                Some('>') => out += "&gt;",
                Some('&') => out += "&amp;",
                Some(c) => out.push(c),
                None => out.push(' '),
            }
        }
        let _ = writeln!(out, "{}", close(last));
        last = Ink::None;
    }
    out
}

fn title(status: u16) -> &'static str {
    match status {
        401 => "Primero tienes que entrar",
        403 => "No puedes ver esta página",
        404 => "No encontramos esta página",
        429 => "Espera un momento",
        500.. => "Algo falló",
        _ => "No se pudo",
    }
}

/// The page that `App` shows to a person when the project has no `App::error_page`. It says only what the problem already told a program.
pub fn error(p: &Problem) -> Response {
    let page = html! {
        (DOCTYPE)
        html lang="es" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                meta name="robots" content="noindex";
                title { (title(p.status)) }
                style { (Html::from_already_escaped(STYLE.into())) }
            }
            body {
                main id=(super::CONTENT) {
                    pre aria-hidden="true" { (Html::from_already_escaped(drawing(p.status))) }
                    h1 { (title(p.status)) }
                    p { (p.detail) }
                    @if !p.errors.is_empty() { ul { @for e in &p.errors { li { (e.field) ": " (e.message) } } } }
                    a href="/" { "Volver al inicio" }
                    footer {
                        svg viewBox="0 0 20 18" aria-hidden="true" { path d="M10 18C3.500 13 0 9.500 0 5.300 0 2.200 2.300 0 5.200 0 7.200 0 9 1 10 2.800 11 1 12.800 0 14.800 0 17.700 0 20 2.200 20 5.300 20 9.500 16.500 13 10 18z"; }
                        "Hecho con Stroma"
                    }
                }
            }
        }
    };
    let safe = "default-src 'none'; style-src 'unsafe-inline'; img-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
    let status = StatusCode::from_u16(p.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    (status, [("content-security-policy", safe), ("x-content-type-options", "nosniff")], page).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_corazon_ocupa_el_lugar_de_cada_cero() {
        let rows = |s: u16| drawing(s).lines().map(|l| l.matches("<i>").count()).max();
        assert_eq!([rows(404), rows(500), rows(429)], [Some(2), Some(4), Some(0)]);
        // Every line closes what it opens, and has the same width...
        for l in drawing(503).lines() {
            assert!(l.matches("<b>").count() == l.matches("</b>").count() && l.matches("<i>").count() == l.matches("</i>").count());
            let plain = ["<b>", "</b>", "<i>", "</i>"].iter().fold(l.to_string(), |s, t| s.replace(t, ""));
            assert_eq!(plain.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&").chars().count(), COLS);
        }
    }
}
