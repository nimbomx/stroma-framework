//! `db migrate`, `migrate db`, `db:mig` and `mig:db` are the same command.
//!
//! It reads the commands of the program, so the ones of a project follow the same rule without doing anything.

use std::ffi::OsString;

use clap::Command;

/// Put it on a command that deletes or undoes data: its verb then has to be written whole, and `--help` says so.
///
/// ```
/// use stroma::clap::{self, Subcommand};
/// #[derive(Subcommand)]
/// enum Notas {
///     /// Junta las notas repetidas
///     #[command(before_help = stroma::command::WHOLE)]
///     Juntar,
/// }
/// ```
///
/// A name that says it, such as `delete`, `reset` or `borrar`, does not need it.
pub const WHOLE: &str = "Borra o deshace datos, así que su nombre se escribe completo.";

/// How the names of what deletes or undoes begin.
const DESTROYS: [&str; 20] = [
    "clean", "clear", "delete", "destroy", "drop", "erase", "prune", "purge", "remove", "reset", "restore", "revert", "rollback", "truncate", "wipe", "borr",
    "elimin", "deshac", "restaur", "vaci",
];

fn destroys(c: &Command) -> bool {
    DESTROYS.iter().any(|d| c.get_name().starts_with(d)) || c.get_before_help().is_some_and(|h| h.to_string() == WHOLE)
}

fn is(c: &Command, word: &str) -> bool {
    c.get_name() == word || c.get_all_aliases().any(|a| a == word)
}

/// 2 if it is its name, 1 if it begins like it, and nothing if it is another.
fn fits(c: &Command, word: &str) -> Option<u8> {
    if is(c, word) { Some(2) } else { c.get_name().starts_with(word).then_some(1) }
}

/// One command that the words may mean.
struct Found<'a> {
    path: Vec<&'a str>,
    /// How many of its words are whole.
    sure: u8,
    /// Its last word is short, and it deletes or undoes.
    careful: bool,
}

/// The arguments as `clap` expects them. What it does not understand stays as it is, for `clap` to explain it.
pub fn understand(all: &Command, args: Vec<OsString>) -> Result<Vec<OsString>, String> {
    let text = |i: usize| args.get(i).and_then(|a| a.to_str()).filter(|a| !a.is_empty() && !a.starts_with('-'));
    let Some(first) = text(1) else { return Ok(args) };
    let (one, two, joined) = match first.split_once(':') {
        Some((a, b)) if !a.is_empty() && !b.is_empty() => (a, Some(b), true),
        _ => (first, text(2), false),
    };
    let known = all.get_subcommands().find(|c| is(c, one));
    // The second word of a command without others inside is what it works with...
    if !joined && known.is_some_and(|c| !c.has_subcommands() || two.is_none_or(|t| c.get_subcommands().any(|v| is(v, t)))) {
        return Ok(args);
    }
    let mut found = vec![];
    if let Some(two) = two {
        for group in all.get_subcommands() {
            for verb in group.get_subcommands() {
                let in_order = fits(group, one).zip(fits(verb, two));
                let turned = fits(group, two).zip(fits(verb, one));
                if let Some((g, v)) = in_order.max(turned) {
                    found.push(Found { path: vec![group.get_name(), verb.get_name()], sure: g + v, careful: v < 2 && destroys(verb) });
                }
            }
        }
    }
    let used = if found.is_empty() && !joined && known.is_none() {
        for c in all.get_subcommands().filter(|c| fits(c, one).is_some()) {
            found.push(Found { path: vec![c.get_name()], sure: 1, careful: destroys(c) });
        }
        2
    } else if joined {
        2
    } else {
        3
    };
    let most = found.iter().map(|f| f.sure).max();
    found.retain(|f| Some(f.sure) == most);
    let said = args[1..used.min(args.len())].iter().map(|a| a.to_string_lossy()).collect::<Vec<_>>().join(" ");
    match found.as_slice() {
        [] => Ok(args),
        [f] if f.careful => Err(format!("`{said}` borra o deshace datos. Escríbelo completo: {}", f.path.join(" "))),
        [f] => Ok(args[..1].iter().cloned().chain(f.path.iter().map(Into::into)).chain(args[used..].iter().cloned()).collect()),
        several => {
            Err(format!("`{said}` puede ser varios comandos. Di cuál:\n\n  {}", several.iter().map(|f| f.path.join(" ")).collect::<Vec<_>>().join("\n  ")))
        }
    }
}

/// `-force` is `--force` if the command has that flag. With a single dash it would be five flags of one letter.
pub fn whole_flags(all: &Command, mut args: Vec<OsString>) -> Vec<OsString> {
    let mut c = all;
    for a in args.iter_mut().skip(1) {
        let Some(s) = a.to_str() else { continue };
        if s == "--" {
            break;
        }
        if let Some(name) = s.strip_prefix('-').filter(|n| n.len() > 1 && !n.starts_with('-')) {
            if c.get_arguments().any(|x| x.get_long() == Some(name) && !x.get_action().takes_values()) {
                *a = format!("--{name}").into();
            }
        } else if let Some(sub) = c.find_subcommand(s) {
            c = sub;
        }
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(words: &str) -> Result<String, String> {
        let group = |name: &'static str, verbs: &[&'static str]| Command::new(name).subcommands(verbs.iter().map(|v| Command::new(*v)));
        let all = Command::new("tienda").subcommands([
            Command::new("serve"),
            Command::new("notes"),
            Command::new("avisar").before_help(WHOLE),
            group("db", &["migrate", "status", "reset"]),
            group("users", &["create", "list", "link"]),
            group("queue", &["status", "retry"]),
            group("files", &["check"]).subcommand(Command::new("juntar").before_help(WHOLE)),
        ]);
        let args = ["tienda"].into_iter().chain(words.split(' ')).map(Into::into).collect();
        understand(&all, args).map(|a| a[1..].iter().map(|x| x.to_string_lossy()).collect::<Vec<_>>().join(" "))
    }

    #[test]
    fn todas_las_formas_son_el_mismo_comando() {
        for w in ["db migrate", "migrate db", "db:migrate", "migrate:db", "db mig", "mig db", "db:mig", "mig:db", "d:m"] {
            assert_eq!(said(w).unwrap(), "db migrate", "{w}");
        }
        assert_eq!(said("create:users ana@x.example Ana --role db").unwrap(), "users create ana@x.example Ana --role db");
        assert_eq!(said("cre us db status").unwrap(), "users create db status");
        assert_eq!(said("check files").unwrap(), "files check");
        assert_eq!(said("st:q").unwrap(), "queue status");
        assert_eq!(said("serv --x").unwrap(), "serve --x");
    }

    #[test]
    fn no_adivina() {
        assert_eq!(said("users li").unwrap_err(), "`users li` puede ser varios comandos. Di cuál:\n\n  users list\n  users link");
        assert!(said("re:db").unwrap_err().ends_with("completo: db reset"));
        for w in ["db res", "db:rese", "jun files", "files:ju", "avi"] {
            assert!(said(w).unwrap_err().contains("borra o deshace"), "{w}");
        }
        assert_eq!(said("reset db").unwrap(), "db reset");
        assert_eq!(said("reset:d").unwrap(), "db reset");
        // What is not ours is for `clap`, and the word after a command is what it works with...
        for w in ["notes db", "nada", "nada:db", "db nada", "db --help", "--help", "serve", "avisar", "db"] {
            assert_eq!(said(w).unwrap(), w);
        }
    }
    #[test]
    fn un_guion_basta_para_una_opcion_sin_valor() {
        let flag = |n: &'static str| clap::Arg::new(n).long(n).action(clap::ArgAction::SetTrue);
        let all =
            Command::new("x").subcommand(Command::new("db").subcommand(Command::new("group").arg(flag("force")).arg(clap::Arg::new("until").long("until"))));
        let said = |w: &str| whole_flags(&all, w.split(' ').map(Into::into).collect()).iter().map(|a| a.to_string_lossy()).collect::<Vec<_>>().join(" ");
        assert_eq!(said("x db group a -force"), "x db group a --force");
        for same in ["x db group a --force", "x -force db group", "x db group -until 2", "x db group -- -force", "x db group -f"] {
            assert_eq!(said(same), same);
        }
    }
}
