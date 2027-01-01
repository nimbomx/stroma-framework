//! The guides, inside the program, so that they are always those of its version.

include!(concat!(env!("OUT_DIR"), "/guides.rs"));

/// Every guide, with its first sentence.
pub fn all() -> String {
    let (mut out, mut last) = (String::new(), "");
    for (name, group, text) in GUIDES {
        if *group != last {
            out += &format!("\n{group}\n");
            last = group;
        }
        let about = text.lines().find(|l| !l.is_empty() && !l.starts_with('#')).unwrap_or("").trim_start_matches("//! ");
        out += &format!("  {name:<18}{about}\n");
    }
    format!("{}\n\nLee una con: stroma guide NOMBRE", out.trim())
}

/// One guide, as Markdown.
pub fn one(name: &str) -> Result<String, String> {
    let g = GUIDES.iter().find(|g| g.0 == name);
    g.map(|g| shown(g.2)).ok_or_else(|| format!("No hay una guía `{name}`. Corre `stroma guide` para ver todas."))
}

/// The guides, without the examples: name and text.
pub fn texts() -> impl Iterator<Item = (&'static str, &'static str)> {
    GUIDES.iter().filter(|g| g.1 != "Ejemplos").map(|g| (g.0, g.2))
}

/// Without the lines that only help to search.
pub fn shown(text: &str) -> String {
    text.lines().filter(|l| !l.starts_with(crate::docs::MARK)).map(|l| format!("{l}\n")).collect()
}
