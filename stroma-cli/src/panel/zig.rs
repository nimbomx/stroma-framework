//! The compiler that makes a program for a Linux server from any computer, without Docker: zig, through `cargo zigbuild`.
//!
//! The one of the computer is used if it has both. If not, they come from PyPI to the cache of the person, after they say yes.

use std::ffi::OsString;
use std::path::PathBuf;

use tokio::process::Command;

use super::local::{Failed, has, run};

/// What is installed, with the SHA-256 of each file: Mac and Linux, Intel and ARM.
const PINNED: &str = "\
ziglang==0.17.1 \
 --hash=sha256:09953b6af7f64168b915180a42774f520f92d86ef6331b28e33915c7e1f0bb23 \
 --hash=sha256:4e0b4b9c02b8d0d220e9948010f860b62ff11d96abb39762eca5fa2ef3f7bc97 \
 --hash=sha256:ea6cc5d87b033cf0aedfbc8f9549a908cae6c50ac31f1698188fa48a74524b54 \
 --hash=sha256:b7c5f02fccd40f89b999ee16a1f5ddced56e6182370f8affe494bcf8a28cf07e
cargo-zigbuild==0.25.1 \
 --hash=sha256:0a59cf90b305e236976de207eafd9cda689d41056e599a01bc95e80a54f5ab59 \
 --hash=sha256:629980ec64a07528b21e0493efe88780fe7faec40a473e25fcbfcff65261b76d \
 --hash=sha256:1d6647f41e8557538f15504031eb1029ca61b7e6d892dcadb01bb03a15a3abd2
";

/// One folder for each version, so that an update never mixes two.
fn own() -> Option<PathBuf> {
    std::env::home_dir().filter(|h| h.is_absolute()).map(|h| h.join(".cache/stroma/zig-0.17.1-0.25.1"))
}

/// The `PATH` for the build, with ours first when it is there.
pub fn path() -> OsString {
    let now = std::env::var_os("PATH").unwrap_or_default();
    let ours = own().map(|o| o.join("bin")).filter(|b| b.join("cargo-zigbuild").exists());
    std::env::join_paths(ours.into_iter().chain(std::env::split_paths(&now))).unwrap_or(now)
}

async fn compiler() -> bool {
    own().is_some_and(|o| o.join("bin/cargo-zigbuild").exists()) || (has("zig").await && has("cargo-zigbuild").await)
}

/// `x86_64-unknown-linux-gnu.2.28` without the version of its libc, as `rustup` calls it.
fn triple(target: &str) -> &str {
    target.split('.').next().unwrap_or(target)
}

/// Whether this computer has what it takes to compile for `target`.
pub async fn ready(target: &str) -> bool {
    compiler().await && run(Command::new("rustup").args(["target", "list", "--installed"])).await.is_ok_and(|l| l.lines().any(|l| l == triple(target)))
}

/// Installs it. Only after the person said yes.
pub async fn install(target: &str) -> Result<(), Failed> {
    if !compiler().await {
        let to = own().ok_or("No sé cuál es tu carpeta de usuario: falta HOME.")?;
        let _ = std::fs::remove_dir_all(&to);
        std::fs::create_dir_all(&to).map_err(|e| format!("No pude crear {}: {e}", to.display()))?;
        let list = to.join("stroma.txt");
        std::fs::write(&list, PINNED).map_err(|e| e.to_string())?;
        let made = async {
            run(Command::new("python3").args(["-m", "venv"]).arg(&to)).await.map_err(|e| {
                format!("Hace falta python3 con venv para bajar zig. En Debian y Ubuntu: `sudo apt install python3-venv`. O instala tú `zig` y `cargo-zigbuild`.\n{e}")
            })?;
            run(Command::new(to.join("bin/python"))
                .args(["-m", "pip", "install", "--quiet", "--disable-pip-version-check", "--no-cache-dir", "--only-binary=:all:", "--require-hashes", "-r"])
                .arg(&list))
            .await
        }
        .await;
        if let Err(e) = made {
            let _ = std::fs::remove_dir_all(&to);
            return Err(format!("No se instaló zig.\n{e}"));
        }
    }
    run(Command::new("rustup").args(["target", "add", triple(target)])).await.map(drop)
}
