use std::path::PathBuf;

use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::{Error, LitStr, Result, Token};

struct Args {
    module: LitStr,
    folder: LitStr,
}

impl Parse for Args {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let module = input.parse()?;
        input.parse::<Token![,]>()?;
        let folder = input.parse()?;
        input.parse::<Option<Token![,]>>()?;
        Ok(Self { module, folder })
    }
}

pub fn migrations(item: TokenStream) -> Result<TokenStream> {
    let Args { module, folder } = syn::parse2(item).map_err(|e| Error::new(e.span(), "migrations! recibe el nombre del módulo y su carpeta"))?;
    let bad = |why: String| Error::new(folder.span(), why);
    let project = std::env::var("CARGO_MANIFEST_DIR").map_err(|e| bad(e.to_string()))?;
    let dir = PathBuf::from(&project).join(folder.value());
    let read = std::fs::read_dir(&dir).map_err(|e| bad(format!("no se pudo leer {}: {e}", dir.display())))?;
    let mut files = vec![];
    for entry in read {
        let path = entry.map_err(|e| bad(e.to_string()))?.path();
        // What is in `freezer/` stays out of the program...
        if path.is_file() && path.extension().is_some_and(|e| e == "sql") {
            let name = path.file_name().and_then(|n| n.to_str()).ok_or_else(|| bad(format!("el nombre de {} no es texto", path.display())))?.to_string();
            let path = path.to_str().ok_or_else(|| bad(format!("la dirección de {} no es texto", path.display())))?.to_string();
            files.push((name, path));
        }
    }
    files.sort();
    let (names, paths): (Vec<_>, Vec<_>) = files.into_iter().unzip();
    Ok(quote! {
        ::stroma::db::Migrations::in_folder(#module, #project, #folder, &[#((#names, include_str!(#paths))),*])
    })
}
