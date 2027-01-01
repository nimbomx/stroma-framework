//! Leaves in the program the version of Stroma that it was built from, so that new projects use the same one, and its guides.

use std::{
    env, fs,
    path::{Path, PathBuf},
};

fn main() {
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git").args(args).output();
        out.ok().filter(|o| o.status.success()).and_then(|o| String::from_utf8(o.stdout).ok()).map(|s| s.trim().to_string()).unwrap_or_default()
    };
    let rev = git(&["rev-parse", "HEAD"]);
    // The tag counts only if it is the commit being built. `cargo install --git` leaves the tags in its own copy, next to this one,
    // so asking there never goes out to the network...
    let tag = format!("v{}", env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION"));
    let from = if git(&["config", "remote.origin.url"]).starts_with("file://") { "origin" } else { "." };
    let marked = !rev.is_empty() && git(&["ls-remote", from, &format!("tags/{tag}"), &format!("tags/{tag}^{{}}")]).lines().any(|l| l.starts_with(&rev));
    println!("cargo::rustc-env=STROMA_TAG={}", if marked { &tag } else { "" });
    println!("cargo::rustc-env=STROMA_REV={}", rev);
    println!("cargo::rerun-if-changed=../.git/refs/tags");
    println!("cargo::rerun-if-changed=../.git/HEAD");
    println!("cargo::rerun-if-changed=../.git/logs/HEAD");

    let docs = Path::new("../docs").canonicalize().expect("la carpeta docs");
    let list = fs::read_to_string(docs.join("guias.tsv")).expect("docs/guias.tsv");
    let mut out = String::from("/// Name, group and text.\nconst GUIDES: &[(&str, &str, &str)] = &[\n");
    for line in list.lines().filter(|l| !l.starts_with('#')) {
        let mut cells = line.split('\t');
        let (Some(name), Some(group)) = (cells.next(), cells.next()) else { continue };
        out += &format!("    ({name:?}, {group:?}, include_str!({:?})),\n", docs.join(format!("{name}.md")));
    }
    let examples = Path::new("../ejemplos/src/bin").canonicalize().expect("la carpeta de ejemplos");
    for (name, file) in programs(&examples, "ejemplo") {
        out += &format!("    ({name:?}, \"Ejemplos\", include_str!({file:?})),\n");
    }
    println!("cargo::rerun-if-changed=../ejemplos/src/bin");
    out += "];\n";
    fs::write(Path::new(&env::var("OUT_DIR").expect("OUT_DIR")).join("guides.rs"), out).expect("guides.rs");
    println!("cargo::rerun-if-changed=../docs/guias.tsv");
}

/// The examples of a folder, in order. One with several files has its own folder: `main.rs` takes its name and the others add theirs.
fn programs(folder: &Path, prefix: &str) -> Vec<(String, PathBuf)> {
    let mut files: Vec<_> = fs::read_dir(folder).expect("los ejemplos").map(|f| f.expect("un ejemplo").path()).collect();
    files.sort();
    let mut all = vec![];
    for f in files {
        let name = match f.file_stem().and_then(|n| n.to_str()).expect("un nombre") {
            "main" => prefix.to_string(),
            n => format!("{prefix}-{n}"),
        };
        if f.is_dir() { all.extend(programs(&f, &name)) } else { all.push((name, f)) }
    }
    all
}
