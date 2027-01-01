//! Cargo solo ve un archivo nuevo en la carpeta si se lo dices.

fn main() {
    println!("cargo:rerun-if-changed=migraciones");
}
