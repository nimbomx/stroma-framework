use proc_macro2::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput, Error, Fields, LitStr, Result};

pub fn data(args: TokenStream, item: TokenStream) -> Result<TokenStream> {
    let row = match args.to_string().as_str() {
        "" => quote!(),
        "row" => quote!(#[derive(::stroma::Row)]),
        _ => return Err(Error::new_spanned(args, "solo existe `row`")),
    };
    Ok(quote! {
        #[derive(Debug, Clone, ::stroma::serde::Serialize, ::stroma::serde::Deserialize, ::stroma::schemars::JsonSchema)]
        #row
        #[serde(crate = "::stroma::serde")]
        #[schemars(crate = "::stroma::schemars")]
        #item
    })
}

pub fn row(item: TokenStream) -> Result<TokenStream> {
    let input: DeriveInput = syn::parse2(item)?;
    let name = &input.ident;
    let Data::Struct(s) = &input.data else { return Err(Error::new_spanned(name, "Row es para un struct con campos")) };
    let Fields::Named(fields) = &s.fields else { return Err(Error::new_spanned(name, "Row es para un struct con campos")) };
    let mut reads = Vec::new();
    for f in &fields.named {
        let id = f.ident.as_ref().unwrap();
        let ty = &f.ty;
        let mut column = id.to_string().trim_start_matches("r#").to_string();
        let mut json = false;
        for a in f.attrs.iter().filter(|a| a.path().is_ident("row")) {
            a.parse_nested_meta(|m| {
                if m.path.is_ident("json") {
                    json = true;
                } else if m.path.is_ident("name") {
                    column = m.value()?.parse::<LitStr>()?.value();
                } else {
                    return Err(m.error("existen `json` y `name`"));
                }
                Ok(())
            })?;
        }
        reads.push(if json { quote!(#id: row.get::<::stroma::db::Json<#ty>>(#column)?.0) } else { quote!(#id: row.get::<#ty>(#column)?) });
    }
    let (ig, tg, wh) = input.generics.split_for_impl();
    if !input.generics.params.is_empty() {
        return Err(Error::new_spanned(ig, "Row no admite genéricos"));
    }
    Ok(quote! {
        impl ::stroma::db::Record for #name #tg #wh {
            fn from_row(row: &::stroma::db::Columns<'_>) -> ::std::result::Result<Self, ::stroma::db::Error> { Ok(Self { #(#reads),* }) }
        }
    })
}
