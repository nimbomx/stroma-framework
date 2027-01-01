use proc_macro2::TokenStream;
use quote::quote;
use syn::{Error, Expr, LitStr, Result};

pub fn sql(item: TokenStream) -> Result<TokenStream> {
    let lit: LitStr = syn::parse2(item).map_err(|e| Error::new(e.span(), "sql! recibe un solo texto, con los valores entre llaves"))?;
    let raw = lit.value();
    let mut text = String::with_capacity(raw.len());
    let mut values: Vec<Expr> = Vec::new();
    let mut rest = raw.as_str();
    while let Some(i) = rest.find(['{', '}']) {
        text.push_str(&rest[..i]);
        let c = &rest[i..=i];
        if rest[i + 1..].starts_with(c) {
            text.push_str(c);
            rest = &rest[i + 2..];
            continue;
        }
        if c == "}" {
            return Err(Error::new(lit.span(), "sobra una `}`; escribe `}}` si va en el SQL"));
        }
        let end = closing(&rest[i + 1..]).ok_or_else(|| Error::new(lit.span(), "falta cerrar una `{`"))?;
        let inner = &rest[i + 1..i + 1 + end];
        let expr: Expr = syn::parse_str(inner).map_err(|e| Error::new(lit.span(), format!("`{{{inner}}}` no es una expresión: {e}")))?;
        values.push(respan(expr, lit.span()));
        text.push_str(&format!("${}", values.len()));
        rest = &rest[i + 2 + end..];
    }
    text.push_str(rest);
    Ok(quote! {
        ::stroma::db::Query::new_static(#text, ::std::vec![#(::stroma::db::ToValue::to_value(&(#values))),*])
    })
}

/// Where the value ends, letting it hold braces of its own.
fn closing(s: &str) -> Option<usize> {
    let mut depth = 0;
    for (i, c) in s.char_indices() {
        match c {
            '{' => depth += 1,
            '}' if depth == 0 => return Some(i),
            '}' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// Points the errors of a value at the query, and lets it see the variables around it.
fn respan(e: Expr, span: proc_macro2::Span) -> Expr {
    fn walk(t: TokenStream, span: proc_macro2::Span) -> TokenStream {
        t.into_iter()
            .map(|mut tt| {
                if let proc_macro2::TokenTree::Group(g) = &tt {
                    tt = proc_macro2::Group::new(g.delimiter(), walk(g.stream(), span)).into();
                }
                tt.set_span(span);
                tt
            })
            .collect()
    }
    syn::parse2(walk(quote!(#e), span)).unwrap_or(e)
}
