//! How the tool looks at a terminal: the heart, the red of Stroma, and questions that are answered with the arrows.
//!
//! Colour is only added on top. A script, an agent or `NO_COLOR` receive the same letters as always, and no question that waits for a key.

use std::io::IsTerminal;

use clap::builder::styling::{Ansi256Color, Color, RgbColor, Style, Styles};
use console::{Key, Term, truncate_str};

const RED: Style = Style::new().fg_color(Some(Color::Ansi256(Ansi256Color(160)))).bold();
const MUTED: Style = Style::new().fg_color(Some(Color::Ansi256(Ansi256Color(243))));
/// The tissue, which is only a drawing.
const FAINT: Style = Style::new().fg_color(Some(Color::Ansi256(Ansi256Color(240))));
const BOLD: Style = Style::new().bold();

/// The colours of `--help` and of a command that is wrong. `clap` leaves them out by itself when nobody looks.
pub const HELP: Styles = Styles::plain().header(RED).usage(RED).error(RED).invalid(RED).literal(BOLD).valid(BOLD).placeholder(MUTED);

/// The name.
const NAME: [&str; 4] =
    ["       █                         ", "▄▀▀▀▀ ▀█▀▀ █▄▀▀ ▄▀▀▀▄ █▀█▀▄  ▀▀▀▄", " ▀▀▀▄  █   █    █   █ █ █ █ ▄▀▀▀█", "▀▀▀▀    ▀▀ ▀     ▀▀▀  ▀ ▀ ▀  ▀▀▀▀"];
/// The letters of the drawing.
const CODE: &str = r#"App::new("Tienda").mount("/",Inicio).mount("/tazas",Tazas.guard(puerta)).docs();#[api]impl Tazas{#[get("/{id}")]async fn ver"#;
const COLS: usize = 30;
const ROWS: usize = 11;

/// The exact red where the terminal can show it, and the nearest one where it cannot.
fn red() -> Style {
    let exact = std::env::var("COLORTERM").is_ok_and(|c| c == "truecolor" || c == "24bit");
    if exact { RED.fg_color(Some(Color::Rgb(RgbColor(0xdc, 0x1f, 0x3a)))) } else { RED }
}

fn dyed(s: Style, text: &str) -> String {
    format!("{s}{text}{s:#}")
}

/// Whether whoever reads there is a person who wants colour.
fn seen(is_terminal: bool) -> bool {
    is_terminal && std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty()) && std::env::var("TERM").is_ok_and(|t| t != "dumb")
}
/// For the answer of a command.
pub fn out() -> bool {
    seen(std::io::stdout().is_terminal())
}
/// For questions and failures.
pub fn err() -> bool {
    seen(std::io::stderr().is_terminal())
}

/// The line that changes while a project is built.
pub fn working(what: &str) -> String {
    dyed(MUTED, &truncate_str(&format!("Compilando {what}"), usize::from(Term::stderr().size().1).saturating_sub(1), "…"))
}

/// A heading of `--help` with its lines, in the colours of the others.
pub fn section(title: &str, lines: &[String]) -> String {
    let each = lines.iter().map(|l| match l.strip_prefix("  ").and_then(|r| r.split_once(' ')) {
        Some((name, rest)) if !name.is_empty() => format!("  {} {rest}", dyed(BOLD, name)),
        _ => l.clone(),
    });
    format!("{}\n{}", dyed(RED, title), each.collect::<Vec<_>>().join("\n"))
}

/// A heart held by a tissue of code, like the one of the page of an error, with the name and the version. An empty text where it does not fit.
pub fn banner() -> String {
    if Term::stderr().size_checked().is_some_and(|(_, w)| usize::from(w) < COLS + 40) {
        return String::new();
    }
    drawing()
}

fn drawing() -> String {
    let mut letters = CODE.chars().cycle();
    let mut seed = 0x5f37_59df_u32;
    let mut out = String::from("\n");
    for row in 0..ROWS {
        out += "  ";
        for col in 0..COLS {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            #[allow(clippy::cast_precision_loss)]
            let (x, y) = ((col as f64 - 14.5) / 9.6, 0.12 - (row as f64 - 4.9) / 4.6);
            let heart = (x * x + y * y - 1.0).powi(3) < x * x * y * y * y;
            let edge = (row.min(ROWS - 1 - row) * 16).min(col.min(COLS - 1 - col) * 8);
            let letter = letters.next().unwrap_or(' ').to_string();
            if heart {
                out += &dyed(red(), &letter);
            } else if (seed >> 8) as usize % 100 < 14 + edge {
                out += &dyed(FAINT, &letter);
            } else {
                out.push(' ');
            }
        }
        if let Some(line) = row.checked_sub(3).and_then(|r| NAME.get(r)) {
            out += &format!("   {}", line.trim_end());
        } else if row == 8 {
            out += &format!("   {}", dyed(MUTED, env!("CARGO_PKG_VERSION")));
        }
        out.push('\n');
    }
    out + "\n"
}

/// The same text with colour: titles, commands, code and addresses. It does not change a single letter.
pub fn paint(text: &str) -> String {
    let mut code = false;
    let lines = text.split('\n').map(|l| {
        let body = l.trim_start();
        let pad = &l[..l.len() - body.len()];
        if body.starts_with("```") {
            code = !code;
            return dyed(MUTED, l);
        }
        if code || body.is_empty() || pad.len() > 3 {
            return l.to_string();
        }
        if pad.is_empty() {
            if body.starts_with("# ") || body.starts_with("## ") || body.starts_with("### ") {
                return dyed(red(), l);
            }
            return match ["Listo", "Funciona"].iter().find(|w| body.starts_with(**w)) {
                Some(w) => dyed(red(), w) + &spans(&body[w.len()..]),
                None => spans(l),
            };
        }
        if body.starts_with("# ") {
            return pad.to_string() + &dyed(MUTED, body);
        }
        // `  r2  Guardar archivos` is a name and what it is, and `  cd tienda` is a command...
        match body.find("  ") {
            Some(i) if body.as_bytes()[0].is_ascii_digit() => format!("{pad}{}{}", dyed(red(), &body[..i]), &body[i..]),
            Some(i) => format!("{pad}{}{}", dyed(BOLD, &body[..i]), spans(&body[i..])),
            None => pad.to_string() + &dyed(BOLD, body),
        }
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// What goes between grave accents, and the addresses.
fn spans(line: &str) -> String {
    if line.matches('`').count() % 2 == 1 {
        return line.into();
    }
    let link = Style::new().underline();
    let parts = line.split('`').enumerate().map(|(i, part)| {
        if i % 2 == 1 {
            return dyed(BOLD, &format!("`{part}`"));
        }
        let words = part.split_inclusive(' ').map(|w| {
            let bare = w.trim_end_matches([' ', '.', ',', ')', ':']);
            if bare.starts_with("http://") || bare.starts_with("https://") { dyed(link, bare) + &w[bare.len()..] } else { w.into() }
        });
        words.collect::<String>()
    });
    parts.collect()
}

/// A failure, as the person sees it.
pub fn failed(why: &str) -> String {
    format!("{} {}", dyed(red(), "✕"), paint(why))
}

/// One answer: what is written, and what it is.
pub type Answer<'a> = (&'a str, &'a str);

/// The question with its answers one under the other, with `at` chosen.
fn menu(question: &str, all: &[Answer], at: usize, width: usize) -> Vec<String> {
    let room = all.iter().map(|a| a.0.chars().count()).max().unwrap_or(0);
    let mut lines = vec![format!("  {} {}", dyed(red(), "♥"), dyed(BOLD, question))];
    for (i, (name, about)) in all.iter().enumerate() {
        let pad = " ".repeat(room - name.chars().count());
        lines.push(if i == at {
            format!("  {} {} {}{pad}  {about}", dyed(MUTED, "│"), dyed(red(), "›"), dyed(red(), name))
        } else {
            format!("  {}   {name}{pad}  {}", dyed(MUTED, "│"), dyed(MUTED, about))
        });
    }
    lines.push(format!("  {}", dyed(MUTED, "╰ ↑ ↓ para moverte, Enter para elegir")));
    // A line that wraps would leave a piece behind when the menu is drawn again...
    lines.iter().map(|l| truncate_str(l, width.saturating_sub(1), "…").into_owned()).collect()
}

/// Asks with the arrows, a number or the first letter, and leaves one line with the answer. `None` when the person leaves.
pub fn choose(question: &str, all: &[Answer]) -> std::io::Result<Option<usize>> {
    let t = Term::stderr();
    let draw = |at: usize| t.write_str(&(menu(question, all, at, usize::from(t.size().1)).join("\n") + "\n"));
    let mut at = 0;
    t.hide_cursor()?;
    draw(at)?;
    let chosen = loop {
        let key = match t.read_key_raw() {
            Ok(k) => k,
            Err(e) => {
                t.show_cursor()?;
                return Err(e);
            }
        };
        at = match key {
            Key::ArrowUp | Key::BackTab => (at + all.len() - 1) % all.len(),
            Key::ArrowDown | Key::Tab => (at + 1) % all.len(),
            Key::Enter => break Some(at),
            Key::Escape | Key::CtrlC => break None,
            Key::Char(c) => match c.to_digit(10) {
                Some(n) => (n as usize).checked_sub(1).filter(|n| *n < all.len()).unwrap_or(at),
                None => (1..=all.len()).map(|n| (at + n) % all.len()).find(|i| all[*i].0.starts_with(c)).unwrap_or(at),
            },
            _ => at,
        };
        t.clear_last_lines(all.len() + 2)?;
        draw(at)?;
    };
    t.clear_last_lines(all.len() + 2)?;
    t.show_cursor()?;
    if let Some(i) = chosen {
        t.write_line(&format!("  {} {question} {}", dyed(red(), "♥"), dyed(BOLD, all[i].0)))?;
        t.write_line(&format!("  {}", dyed(MUTED, "│")))?;
    }
    Ok(chosen)
}

#[cfg(test)]
mod tests {
    use console::{measure_text_width, strip_ansi_codes};

    use super::*;

    #[test]
    fn el_color_no_cambia_ninguna_letra() {
        for (_, text) in crate::guides::texts() {
            assert_eq!(strip_ansi_codes(&paint(text)), text);
        }
        for text in [crate::add::menu(), crate::guides::all(), "Listo: tienda/\n\n  cd tienda\n  # en .env\n\nAbre http://localhost:8080/setup.".into()] {
            assert!(strip_ansi_codes(&paint(&text)) == text && paint(&text) != text);
        }
    }

    #[test]
    fn el_menu_cabe_en_la_terminal_y_el_dibujo_es_parejo() {
        let all = [("limpia", "Cuentas y un módulo de ejemplo"), ("demo", "Una tienda con páginas, sesiones y WebSockets")];
        for width in [30, 80] {
            let lines = menu("¿Con qué empieza?", &all, 1, width);
            assert!(lines.len() == 4 && lines.iter().all(|l| measure_text_width(l) < width), "{lines:?}");
        }
        let art = drawing();
        assert!(art.lines().all(|l| measure_text_width(l) < COLS + 40) && strip_ansi_codes(&art).contains(NAME[1].trim_end()));
        assert!(!seen(false));
    }
}
