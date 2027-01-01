use proc_macro2::TokenStream;
use quote::{ToTokens, format_ident, quote};
use syn::{Attribute, Error, Expr, FnArg, GenericArgument, ImplItem, ImplItemFn, ItemImpl, LitInt, LitStr, Pat, PathArguments, Result, ReturnType, Type};

/// What `#[tool(...)]` says of a method.
#[derive(Default)]
struct ToolArgs {
    name: Option<String>,
    scope: Option<String>,
    read_only: bool,
    destructive: bool,
    hide: bool,
}

enum Place {
    Path,
    Query,
    QueryAll,
    Body,
    Form,
    Extract,
    Who,
}

struct Arg {
    name: syn::Ident,
    ty: Type,
    place: Place,
    /// The `///` over the parameter, which Rust only allows because the macro takes it out.
    doc: String,
}

/// How the value that a method returns becomes an answer.
enum Answer {
    Raw,
    Unit,
    Text,
    Json(Type),
}

struct Method {
    ident: syn::Ident,
    route: Option<(String, LitStr)>,
    status: Option<u16>,
    doc: String,
    args: Vec<Arg>,
    fallible: bool,
    answer: Answer,
    is_async: bool,
    tool: Option<ToolArgs>,
}

const VERBS: [&str; 5] = ["get", "post", "put", "patch", "delete"];

pub fn api(args: TokenStream, item: TokenStream) -> Result<TokenStream> {
    let mut guard: Option<Type> = None;
    let mut prefix: Option<String> = None;
    let parser = syn::meta::parser(|m| {
        if m.path.is_ident("guard") {
            guard = Some(m.value()?.parse()?);
        } else if m.path.is_ident("tools") {
            prefix = Some(if m.input.peek(syn::Token![=]) { m.value()?.parse::<LitStr>()?.value() } else { String::new() });
        } else {
            return Err(m.error("existen `guard = Tipo` y `tools = \"prefijo_\"`"));
        }
        Ok(())
    });
    syn::parse::Parser::parse2(parser, args)?;
    let mut item: ItemImpl = syn::parse2(item)?;
    let methods = read(&mut item, guard.as_ref(), prefix.is_some())?;
    let me = item.self_ty.clone();
    let summary = doc_of(&item.attrs);
    let who: Type = guard.unwrap_or_else(|| syn::parse_quote!(()));
    let routes = methods.iter().filter(|m| m.route.is_some()).map(|m| route(m, &who)).collect::<Result<Vec<_>>>()?;
    let tools = match prefix {
        Some(p) => toolbox(&me, &p, &methods)?,
        None => quote!(),
    };
    Ok(quote! {
        #item
        impl ::stroma::Routes for #me {
            type Who = #who;
            fn routes(self) -> ::stroma::Module<#who> {
                let me = ::std::sync::Arc::new(self);
                let m = ::stroma::Module::<#who>::new(#summary);
                #(let m = #routes;)*
                m
            }
        }
        #tools
    })
}

pub fn tools(args: TokenStream, item: TokenStream) -> Result<TokenStream> {
    let mut prefix = String::new();
    let mut guard: Option<Type> = None;
    let parser = syn::meta::parser(|m| {
        if m.path.is_ident("prefix") {
            prefix = m.value()?.parse::<LitStr>()?.value();
        } else if m.path.is_ident("guard") {
            guard = Some(m.value()?.parse()?);
        } else {
            return Err(m.error("existen `prefix = \"notas_\"` y `guard = Tipo`"));
        }
        Ok(())
    });
    syn::parse::Parser::parse2(parser, args)?;
    let mut item: ItemImpl = syn::parse2(item)?;
    let methods = read(&mut item, guard.as_ref(), false)?;
    let me = item.self_ty.clone();
    let tools = toolbox(&me, &prefix, &methods)?;
    Ok(quote!(#item #tools))
}

/// Reads the methods and takes our attributes out of them.
fn read(item: &mut ItemImpl, guard: Option<&Type>, all_tools: bool) -> Result<Vec<Method>> {
    let mut out = Vec::new();
    for it in &mut item.items {
        let ImplItem::Fn(f) = it else { continue };
        if let Some(m) = method(f, guard, all_tools)? {
            out.push(m);
        }
    }
    Ok(out)
}

fn method(f: &mut ImplItemFn, guard: Option<&Type>, all_tools: bool) -> Result<Option<Method>> {
    let mut route = None;
    let mut status = None;
    let mut tool: Option<ToolArgs> = None;
    let mut keep = Vec::new();
    for a in std::mem::take(&mut f.attrs) {
        if let Some(v) = VERBS.iter().find(|v| a.path().is_ident(v)) {
            let (path, st) = a.parse_args_with(|i: syn::parse::ParseStream| {
                let path: LitStr = i.parse()?;
                let mut st = None;
                if i.peek(syn::Token![,]) {
                    i.parse::<syn::Token![,]>()?;
                    let k: syn::Ident = i.parse()?;
                    if k != "status" {
                        return Err(Error::new(k.span(), "solo existe `status`"));
                    }
                    i.parse::<syn::Token![=]>()?;
                    st = Some(i.parse::<LitInt>()?.base10_parse::<u16>()?);
                }
                Ok((path, st))
            })?;
            if !path.value().starts_with('/') {
                return Err(Error::new(path.span(), "una ruta empieza con `/`"));
            }
            route = Some((v.to_uppercase(), path));
            status = st;
        } else if a.path().is_ident("tool") {
            tool = Some(tool_args(&a)?);
        } else {
            keep.push(a);
        }
    }
    f.attrs = keep;
    if route.is_none() && tool.is_none() {
        return Ok(None);
    }
    if tool.is_none() && all_tools {
        tool = Some(ToolArgs::default());
    }
    let verb = route.as_ref().map(|r| r.0.clone()).unwrap_or_default();
    if let Some(t) = &mut tool {
        t.read_only |= verb == "GET";
        t.destructive |= verb == "DELETE";
    }
    let in_path: Vec<String> = route.as_ref().map(|r| path_names(&r.1.value())).unwrap_or_default();
    let mut args = Vec::new();
    let mut has_self = false;
    for a in &mut f.sig.inputs {
        let t = match a {
            FnArg::Receiver(r) => {
                has_self = matches!(r.kind, syn::ReceiverKind::Reference(_, _, None));
                continue;
            }
            FnArg::Typed(t) => t,
        };
        let mut place = None;
        let mut keep = Vec::new();
        let doc = doc_of(&t.attrs);
        for a in std::mem::take(&mut t.attrs) {
            let p = a.path();
            if p.is_ident("query") {
                place = Some(Place::QueryAll);
            } else if p.is_ident("form") {
                place = Some(Place::Form);
            } else if p.is_ident("extract") {
                place = Some(Place::Extract);
            } else if p.is_ident("doc") {
            } else {
                keep.push(a);
            }
        }
        t.attrs = keep;
        let Pat::Ident(p) = &*t.pat else {
            if matches!(place, Some(Place::Extract)) {
                args.push(Arg { name: format_ident!("extra{}", args.len()), ty: (*t.ty).clone(), place: Place::Extract, doc });
                continue;
            }
            return Err(Error::new_spanned(&t.pat, "dale un nombre al parámetro"));
        };
        let name = p.ident.clone();
        let place = place.unwrap_or_else(|| {
            if guard.is_some_and(|g| g.to_token_stream().to_string() == t.ty.to_token_stream().to_string()) {
                Place::Who
            } else if in_path.contains(&name.to_string()) {
                Place::Path
            } else if verb == "GET" || verb == "DELETE" || verb.is_empty() {
                Place::Query
            } else {
                Place::Body
            }
        });
        args.push(Arg { name, ty: (*t.ty).clone(), place, doc });
    }
    if !has_self {
        return Err(Error::new_spanned(&f.sig, "el método recibe `&self`"));
    }
    for n in &in_path {
        if !args.iter().any(|a| a.name == n) && !args.iter().any(|a| matches!(a.place, Place::Extract)) {
            return Err(Error::new_spanned(&f.sig.ident, format!("la ruta pide `{n}` y el método no lo recibe")));
        }
    }
    let bodies: Vec<_> = args.iter().filter(|a| matches!(a.place, Place::Body | Place::Form)).collect();
    if bodies.len() > 1 {
        return Err(Error::new_spanned(&bodies[1].name, "una petición tiene un solo cuerpo: junta los campos en un struct"));
    }
    if route.is_none()
        && let Some(a) = args.iter().find(|a| !matches!(a.place, Place::Query | Place::Who))
    {
        return Err(Error::new_spanned(&a.name, "una herramienta solo recibe datos y a quien pide"));
    }
    let (fallible, answer) = answer(&f.sig.output);
    Ok(Some(Method { ident: f.sig.ident.clone(), route, status, doc: doc_of(&f.attrs), args, fallible, answer, is_async: f.sig.asyncness.is_some(), tool }))
}

fn tool_args(a: &Attribute) -> Result<ToolArgs> {
    let mut t = ToolArgs::default();
    if matches!(a.meta, syn::Meta::Path(_)) {
        return Ok(t);
    }
    a.parse_nested_meta(|m| {
        if m.path.is_ident("name") {
            t.name = Some(m.value()?.parse::<LitStr>()?.value());
        } else if m.path.is_ident("scope") {
            t.scope = Some(m.value()?.parse::<LitStr>()?.value());
        } else if m.path.is_ident("read_only") {
            t.read_only = true;
        } else if m.path.is_ident("destructive") {
            t.destructive = true;
        } else if m.path.is_ident("hide") {
            t.hide = true;
        } else {
            return Err(m.error("existen `name`, `scope`, `read_only`, `destructive` y `hide`"));
        }
        Ok(())
    })?;
    Ok(t)
}

fn path_names(p: &str) -> Vec<String> {
    p.split('/').filter_map(|s| s.strip_prefix('{')?.strip_suffix('}')).map(|s| s.trim_start_matches('*').to_string()).collect()
}

fn doc_of(attrs: &[Attribute]) -> String {
    let mut out: Vec<String> = Vec::new();
    for a in attrs.iter().filter(|a| a.path().is_ident("doc")) {
        if let syn::Meta::NameValue(nv) = &a.meta
            && let Expr::Lit(l) = &nv.value
            && let syn::Lit::Str(s) = &l.lit
        {
            out.push(s.value().trim().to_string());
        }
    }
    out.join(" ").trim().to_string()
}

fn last_name(t: &Type) -> String {
    match t {
        Type::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()).unwrap_or_default(),
        _ => String::new(),
    }
}

/// The `T` of `Sent<T>`.
fn sent(t: &Type) -> Option<&Type> {
    let Type::Path(p) = t else { return None };
    let last = p.path.segments.last().filter(|s| s.ident == "Sent")?;
    let PathArguments::AngleBracketed(g) = &last.arguments else { return None };
    g.args.iter().find_map(|a| if let GenericArgument::Type(t) = a { Some(t) } else { None })
}

fn answer(r: &ReturnType) -> (bool, Answer) {
    let ReturnType::Type(_, t) = r else { return (false, Answer::Unit) };
    let mut ty: Type = (**t).clone();
    let mut fallible = false;
    if last_name(&ty) == "Result"
        && let Type::Path(p) = &ty
        && let PathArguments::AngleBracketed(g) = &p.path.segments.last().unwrap().arguments
        && let Some(GenericArgument::Type(first)) = g.args.first()
    {
        ty = first.clone();
        fallible = true;
    }
    let kind = match &ty {
        Type::Tuple(t) if t.elems.is_empty() => Answer::Unit,
        Type::ImplTrait(_) => Answer::Raw,
        _ => match last_name(&ty).as_str() {
            "Response" | "Html" | "Redirect" | "Markup" | "PreEscaped" => Answer::Raw,
            "String" => Answer::Text,
            _ => Answer::Json(ty),
        },
    };
    (fallible, kind)
}

/// The struct that reads several named values at once.
fn holder(name: &str, args: &[&Arg]) -> TokenStream {
    let id = format_ident!("{name}");
    let names = args.iter().map(|a| &a.name);
    let types = args.iter().map(|a| &a.ty);
    // A list that nobody chose from does not travel...
    let empty = args.iter().map(|a| (last_name(&a.ty) == "Vec").then(|| quote!(#[serde(default)])));
    quote! {
        #[derive(::stroma::serde::Deserialize)]
        #[serde(crate = "::stroma::serde")]
        struct #id { #(#empty #names: #types),* }
    }
}

fn route(m: &Method, who: &Type) -> Result<TokenStream> {
    let (verb, path) = m.route.as_ref().unwrap();
    let ident = &m.ident;
    let of = |f: fn(&Place) -> bool| m.args.iter().filter(|a| f(&a.place)).collect::<Vec<&Arg>>();
    let (paths, queries) = (of(|p| matches!(p, Place::Path)), of(|p| matches!(p, Place::Query)));
    let mut structs = Vec::new();
    let mut takes = Vec::new();
    let mut opens = Vec::new();
    for (list, kind, ext) in [(&paths, "PathArgs", quote!(::stroma::http::Path)), (&queries, "QueryArgs", quote!(::stroma::http::Query))] {
        if list.is_empty() {
            continue;
        }
        structs.push(holder(kind, list));
        let id = format_ident!("{kind}");
        let var = format_ident!("from_{}", kind.to_lowercase());
        let names: Vec<_> = list.iter().map(|a| &a.name).collect();
        takes.push(quote!(#var: #ext<#id>));
        opens.push(quote!(let #id { #(#names),* } = #var.0;));
    }
    let mut last = Vec::new();
    let mut checks = Vec::new();
    for a in &m.args {
        let (n, t) = (&a.name, &a.ty);
        match a.place {
            Place::QueryAll => {
                takes.push(quote!(::stroma::http::Query(#n): ::stroma::http::Query<#t>));
                checks.push(quote!(::stroma::__::check!(#n);));
            }
            Place::Who => takes.push(quote!(::stroma::http::Who(#n): ::stroma::http::Who<#t>)),
            Place::Extract => last.push(quote!(#n: #t)),
            _ => {}
        }
    }
    for a in &m.args {
        let (n, t) = (&a.name, &a.ty);
        if let (Place::Form, Some(inner)) = (&a.place, sent(t)) {
            last.push(quote!(#n: #t));
            checks.push(quote!(let #n = ::stroma::__::check_sent!(#n, #inner);));
            continue;
        }
        let ext = match a.place {
            Place::Body => quote!(::stroma::http::Json),
            Place::Form => quote!(::stroma::http::Form),
            _ => continue,
        };
        last.push(quote!(#ext(#n): #ext<#t>));
        checks.push(quote!(::stroma::__::check!(#n);));
    }
    let names = m.args.iter().map(|a| &a.name);
    let wait = m.is_async.then(|| quote!(.await));
    let call = quote!(me.#ident(#(#names),*)#wait);
    let call = if m.fallible {
        quote!(match #call { Ok(v) => v, Err(e) => return ::stroma::axum::response::IntoResponse::into_response(::stroma::Problem::from(e)) })
    } else {
        call
    };
    let status = m.status.unwrap_or(if matches!(m.answer, Answer::Unit) { 204 } else { 200 });
    let send = match &m.answer {
        Answer::Raw => quote!(::stroma::axum::response::IntoResponse::into_response(#call)),
        Answer::Unit => quote!({ #call; ::stroma::http::empty(#status) }),
        Answer::Text => quote!(::stroma::http::text(#status, #call)),
        Answer::Json(_) => quote!(::stroma::http::json(#status, &#call)),
    };
    let params = m.args.iter().filter_map(|a| {
        let (n, t, d) = (a.name.to_string(), &a.ty, &a.doc);
        let optional = matches!(last_name(t).as_str(), "Option" | "Vec");
        Some(match a.place {
            Place::Path => quote!(.path_param::<#t>(#n, #d)),
            Place::Query => quote!(.query_param::<#t>(#n, !#optional, #d)),
            Place::QueryAll => quote!(.query_all::<#t>()),
            Place::Body => quote!(.body::<#t>("application/json")),
            Place::Form => {
                let t = sent(t).unwrap_or(t);
                quote!(.body::<#t>("application/x-www-form-urlencoded"))
            }
            Place::Extract | Place::Who => return None,
        })
    });
    let answers = match &m.answer {
        Answer::Raw => quote!(),
        Answer::Unit => quote!(.empty(#status)),
        Answer::Text => quote!(.text(#status)),
        Answer::Json(t) => quote!(.json::<#t>(#status)),
    };
    let (op, doc, fallible) = (ident.to_string(), &m.doc, m.fallible);
    let verb = format_ident!("{verb}");
    let _ = who;
    Ok(quote! {{
        #(#structs)*
        let me = ::std::sync::Arc::clone(&me);
        m.route(
            ::stroma::openapi::Endpoint::new(::stroma::axum::http::Method::#verb, #path, #op, #doc, #fallible)#(#params)*#answers,
            move |#(#takes,)* #(#last),*| {
                let me = ::std::sync::Arc::clone(&me);
                async move {
                    #(#opens)*
                    #(#checks)*
                    #send
                }
            },
        )
    }})
}

fn toolbox(me: &Type, prefix: &str, methods: &[Method]) -> Result<TokenStream> {
    let mut adds = Vec::new();
    for m in methods {
        let Some(t) = &m.tool else { continue };
        // What only makes sense in a browser is not a tool...
        let web = m.args.iter().any(|a| matches!(a.place, Place::Extract | Place::Form)) || matches!(m.answer, Answer::Raw);
        if t.hide || web {
            continue;
        }
        if m.doc.is_empty() {
            return Err(Error::new(m.ident.span(), "le falta un comentario `///`: es lo que el modelo lee para saber cuándo usarla"));
        }
        let name = t.name.clone().unwrap_or_else(|| format!("{prefix}{}", m.ident));
        let (doc, ro, de, scope) = (&m.doc, t.read_only, t.destructive, t.scope.clone().unwrap_or_default());
        let mut params = Vec::new();
        let mut known = Vec::new();
        let mut takes = Vec::new();
        for a in &m.args {
            let (n, ty, s, doc) = (&a.name, &a.ty, a.name.to_string(), &a.doc);
            if matches!(a.place, Place::Who) {
                takes.push(quote!(let #n: #ty = cx.who()?;));
                continue;
            }
            let optional = last_name(ty) == "Option";
            params.push(quote!(::stroma::tools::param::<#ty>(#s, !#optional, #doc)));
            known.push(s.clone());
            takes.push(quote!(let #n: #ty = args.take(#s)?;));
            if matches!(a.place, Place::Body | Place::QueryAll) {
                takes.push(quote!(::stroma::__::check_tool!(#n);));
            }
        }
        let names = m.args.iter().map(|a| &a.name);
        let ident = &m.ident;
        let wait = m.is_async.then(|| quote!(.await));
        let mut call = quote!(me.#ident(#(#names),*)#wait);
        if m.fallible {
            call = quote!(match #call { Ok(v) => v, Err(e) => return Err(::stroma::Problem::from(e).into()) });
        }
        let send = match m.answer {
            Answer::Unit => quote!({ #call; ::stroma::tools::Reply::ok("ok") }),
            Answer::Text => quote!(::stroma::tools::Reply::ok(#call)),
            _ => quote!(::stroma::tools::Reply::json(&#call)),
        };
        adds.push(quote! {{
            let me = ::std::sync::Arc::clone(&me);
            all.with(
                ::stroma::tools::Tool {
                    name: #name.into(), description: #doc.into(), input_schema: ::stroma::tools::schema(::std::vec![#(#params),*]),
                    read_only: #ro, destructive: #de, scope: #scope.into(),
                },
                move |args, cx| {
                    let me = ::std::sync::Arc::clone(&me);
                    async move {
                        #[allow(unused_mut)]
                        let mut args = ::stroma::tools::Args::read(args, &[#(#known),*])?;
                        #(#takes)*
                        Ok(#send)
                    }
                },
            )
        }});
    }
    Ok(quote! {
        impl ::stroma::tools::Tools for #me {
            fn tools(self) -> ::stroma::tools::Toolbox {
                let me = ::std::sync::Arc::new(self);
                let all = ::stroma::tools::Toolbox::new();
                #(let all = #adds;)*
                all
            }
        }
    })
}
