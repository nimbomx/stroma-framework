use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::parse::{Parse, ParseStream};
use syn::{Data, DeriveInput, Error, Fields, LitInt, LitStr, Result, Token};

enum Rule {
    From,
    Says(LitInt, LitStr),
}

impl Parse for Rule {
    fn parse(input: ParseStream) -> Result<Self> {
        if input.peek(syn::Ident) {
            let word: syn::Ident = input.parse()?;
            return if word == "from" { Ok(Rule::From) } else { Err(Error::new(word.span(), "escribe `from`, o un estado y una frase")) };
        }
        let status: LitInt = input.parse()?;
        input.parse::<Token![,]>()?;
        Ok(Rule::Says(status, input.parse()?))
    }
}

pub fn fail(item: TokenStream) -> Result<TokenStream> {
    let input: DeriveInput = syn::parse2(item)?;
    let name = &input.ident;
    let Data::Enum(e) = &input.data else { return Err(Error::new_spanned(name, "Fail es para un enum")) };
    let (mut shows, mut problems, mut froms) = (Vec::new(), Vec::new(), Vec::new());
    for v in &e.variants {
        let id = &v.ident;
        let rule: Rule = match v.attrs.iter().find(|a| a.path().is_ident("fail")) {
            Some(a) => a.parse_args()?,
            None => return Err(Error::new_spanned(id, "le falta `#[fail(estado, \"frase para la persona\")]`")),
        };
        match rule {
            Rule::From => {
                let Fields::Unnamed(u) = &v.fields else { return Err(Error::new_spanned(id, "`from` envuelve un solo valor: `Base(db::Error)`")) };
                if u.unnamed.len() != 1 {
                    return Err(Error::new_spanned(id, "`from` envuelve un solo valor"));
                }
                let ty = &u.unnamed[0].ty;
                shows.push(quote!(Self::#id(e) => ::std::fmt::Display::fmt(e, f)));
                problems.push(quote!(#name::#id(e) => ::std::convert::Into::into(e)));
                froms.push(quote!(impl ::std::convert::From<#ty> for #name { fn from(e: #ty) -> Self { Self::#id(e) } }));
            }
            Rule::Says(status, text) => {
                let code: u16 = status.base10_parse()?;
                if !(400..600).contains(&code) {
                    return Err(Error::new(status.span(), "un fallo va de 400 a 599"));
                }
                let mut words = text.value();
                let pattern = match &v.fields {
                    Fields::Unit => quote!(Self::#id),
                    Fields::Named(n) => {
                        let names = n.named.iter().map(|f| &f.ident);
                        quote!(Self::#id { #(#names),* })
                    }
                    Fields::Unnamed(u) => {
                        let names: Vec<_> = (0..u.unnamed.len()).map(|i| format_ident!("f{i}")).collect();
                        for i in 0..names.len() {
                            words = words.replace(&format!("{{{i}"), &format!("{{f{i}"));
                        }
                        quote!(Self::#id( #(#names),* ))
                    }
                };
                let words = LitStr::new(&words, text.span());
                shows.push(quote!(#pattern => ::std::write!(f, #words)));
                let any = match &v.fields {
                    Fields::Unit => quote!(),
                    Fields::Named(_) => quote!({ .. }),
                    Fields::Unnamed(_) => quote!((..)),
                };
                problems.push(quote!(#name::#id #any => ::stroma::Problem::new(#code, text)));
            }
        }
    }
    Ok(quote! {
        #[allow(unused_variables)]
        impl ::std::fmt::Display for #name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result { match self { #(#shows),* } }
        }
        impl ::std::error::Error for #name {}
        impl ::std::convert::From<#name> for ::stroma::Problem {
            fn from(e: #name) -> Self {
                let text = ::std::string::ToString::to_string(&e);
                match e { #(#problems),* }
            }
        }
        impl ::stroma::axum::response::IntoResponse for #name {
            fn into_response(self) -> ::stroma::axum::response::Response {
                ::stroma::axum::response::IntoResponse::into_response(::stroma::Problem::from(self))
            }
        }
        #(#froms)*
    })
}
