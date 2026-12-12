//! The `vela` attribute macros: Rust items that JavaScript sees natively, each with its
//! TypeScript declaration.
//!
//! - `#[vela::object]` on a struct or enum: it crosses as a JavaScript value.
//!   - A struct with named fields is an object, its fields camelCased (`rename_all =
//!     "none"` keeps them as written), an interface in the declaration. An `Option` field
//!     is optional (`name?: T`). `#[vela(rename = "...")]` names a field or variant;
//!     `#[vela(skip)]` leaves a field out (`Default` when read).
//!   - A struct with one unnamed field is that field; with several, an array.
//!   - An enum of unit variants is a string union of the variants' names. Any other enum
//!     is a union of objects told apart by a `type` property (`tag = "kind"` names it): a
//!     variant's named fields sit beside the tag, an unnamed one is `value`.
//!   - `#[vela::object(input)]` only converts from JavaScript, `(output)` only to it.
//!
//!   Field names are `static` keys (`vela::Key`): a read from an object shaped like the
//!   last one is a slot read, with no name lookup. Doc comments become TSDoc.
//! - `#[vela::function]` on a function: registered with `vela::functions![..]`, under its
//!   name camelCased (`name = "..."` sets it), declared with its parameters' names.

use proc_macro::TokenStream;
use proc_macro2::{Span, TokenStream as Tokens};
use quote::{format_ident, quote};
use syn::{
    Attribute, Data, DeriveInput, Fields, GenericArgument, LitStr, PathArguments, Type,
    parse_macro_input,
};

#[derive(Clone, Copy, PartialEq)]
enum Which {
    From,
    Into,
    Both,
}

/// A struct or enum that crosses to JavaScript as a value: see the crate's documentation.
#[proc_macro_attribute]
pub fn object(args: TokenStream, item: TokenStream) -> TokenStream {
    let mut options = Options::default();
    let mut which = Which::Both;
    let parser = syn::meta::parser(|meta| {
        if meta.path.is_ident("input") {
            which = Which::From;
            return Ok(());
        }
        if meta.path.is_ident("output") {
            which = Which::Into;
            return Ok(());
        }
        options.parse(meta)
    });
    parse_macro_input!(args with parser);
    let mut input = parse_macro_input!(item as DeriveInput);
    let expanded = expand(&input, &options, which);
    strip(&mut input);
    match expanded {
        Ok(impls) => quote!(#input #impls).into(),
        Err(error) => {
            let error = error.into_compile_error();
            quote!(#input #error).into()
        }
    }
}

/// A function JavaScript can import: see the crate's documentation. Next to the function
/// it makes a hidden module of the same name (modules and functions do not share a
/// namespace), whose `export()` [`vela::functions!`] calls.
#[proc_macro_attribute]
pub fn function(args: TokenStream, item: TokenStream) -> TokenStream {
    let mut options = Options::default();
    let parser = syn::meta::parser(|meta| options.parse(meta));
    parse_macro_input!(args with parser);
    let function = parse_macro_input!(item as syn::ItemFn);
    let ident = &function.sig.ident;
    let name = options.rename.unwrap_or_else(|| camel(&ident.to_string()));
    let mut names = Vec::new();
    let mut asynchronous = function.sig.asyncness.is_some();
    for input in &function.sig.inputs {
        let syn::FnArg::Typed(typed) = input else {
            return syn::Error::new_spanned(
                input,
                "#[vela::function] is for free functions, not methods",
            )
            .into_compile_error()
            .into();
        };
        if last_segment(&typed.ty).is_some_and(|segment| segment == "Cx") {
            continue;
        }
        if last_segment(&typed.ty).is_some_and(|segment| segment == "Resolver") {
            asynchronous = true;
            continue;
        }
        names.push(match &*typed.pat {
            syn::Pat::Ident(pat) => camel(&pat.ident.to_string()),
            _ => format!("arg{}", names.len()),
        });
    }
    let doc = tsdoc_text(&function.attrs);
    let new = if asynchronous {
        quote!(new_async)
    } else {
        quote!(new)
    };
    let vis = &function.vis;
    quote! {
        #function
        #[doc(hidden)]
        #vis mod #ident {
            pub fn export() -> ::vela::Export {
                ::vela::Export::#new(#name, super::#ident).params(&[#(#names),*]).doc(#doc)
            }
        }
    }
    .into()
}

/// A struct whose values JavaScript holds as objects of a class: see the crate's
/// documentation.
#[proc_macro_attribute]
pub fn class(args: TokenStream, item: TokenStream) -> TokenStream {
    let mut options = Options::default();
    let parser = syn::meta::parser(|meta| options.parse(meta));
    parse_macro_input!(args with parser);
    let input = parse_macro_input!(item as DeriveInput);
    if !input.generics.params.is_empty() {
        return syn::Error::new_spanned(&input.generics, "#[vela::class] does not support generic types yet")
            .into_compile_error()
            .into();
    }
    let ident = &input.ident;
    let name = options.rename.unwrap_or_else(|| ident.to_string());
    let doc = tsdoc_text(&input.attrs);
    quote! {
        #input
        impl ::vela::HostClass for #ident {
            const NAME: &'static str = #name;
            const DOC: &'static str = #doc;
        }
        impl ::vela::IntoJs for #ident {
            fn into_js(self, cx: &mut ::vela::Cx<'_>) -> ::core::result::Result<::vela::JsValue, ::vela::Throw> {
                ::vela::__class::into_js(self, cx)
            }
            fn ts_type(_: &mut ::vela::Declarations) -> ::std::string::String {
                ::std::string::String::from(#name)
            }
        }
    }
    .into()
}

/// The constructor, methods and accessors of a `#[vela::class]`: its `pub` functions.
/// See the crate's documentation.
#[proc_macro_attribute]
pub fn methods(_args: TokenStream, item: TokenStream) -> TokenStream {
    let mut block = parse_macro_input!(item as syn::ItemImpl);
    match members(&mut block) {
        Ok(members) => {
            let self_ty = &block.self_ty;
            quote! {
                #block
                impl ::vela::Methods for #self_ty {
                    fn members() -> ::std::vec::Vec<::vela::Member> {
                        ::std::vec![#(#members),*]
                    }
                }
            }
            .into()
        }
        Err(error) => {
            let error = error.into_compile_error();
            quote!(#block #error).into()
        }
    }
}

/// What a member's attributes say.
#[derive(Default)]
struct MemberOptions {
    constructor: bool,
    getter: bool,
    setter: bool,
    skip: bool,
    name: Option<String>,
}

/// The `Member`s of `block`'s `pub` functions, its `#[vela(..)]` attributes removed.
fn members(block: &mut syn::ItemImpl) -> syn::Result<Vec<Tokens>> {
    if !block.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(&block.generics, "#[vela::methods] does not support generic types yet"));
    }
    let mut members = Vec::new();
    for item in &mut block.items {
        let syn::ImplItem::Fn(function) = item else {
            continue;
        };
        let mut options = MemberOptions::default();
        for attr in function.attrs.iter().filter(|attr| attr.path().is_ident("vela")) {
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("constructor") {
                    options.constructor = true;
                } else if meta.path.is_ident("getter") {
                    options.getter = true;
                } else if meta.path.is_ident("setter") {
                    options.setter = true;
                } else if meta.path.is_ident("skip") {
                    options.skip = true;
                } else if meta.path.is_ident("name") || meta.path.is_ident("rename") {
                    let value: LitStr = meta.value()?.parse()?;
                    options.name = Some(value.value());
                } else {
                    return Err(meta.error("expected constructor, getter, setter, name or skip"));
                }
                Ok(())
            })?;
        }
        function.attrs.retain(|attr| !attr.path().is_ident("vela"));
        if options.skip || !matches!(function.vis, syn::Visibility::Public(_)) {
            continue;
        }
        members.push(member(function, &options)?);
    }
    Ok(members)
}

/// The `Member` for `function`.
fn member(function: &syn::ImplItemFn, options: &MemberOptions) -> syn::Result<Tokens> {
    let sig = &function.sig;
    let ident = &sig.ident;
    if sig.asyncness.is_some() {
        return Err(syn::Error::new_spanned(sig, "async methods are not supported yet"));
    }
    let receiver = match sig.receiver() {
        Some(receiver) if receiver.reference.is_none() => {
            return Err(syn::Error::new_spanned(receiver, "a method takes &self or &mut self"));
        }
        Some(receiver) => Some(receiver.mutability.is_some()),
        None => None,
    };
    let kind = match (options.constructor, options.getter, options.setter, receiver) {
        (true, _, _, None) => quote!(Constructor),
        (true, ..) => return Err(syn::Error::new_spanned(sig, "a constructor takes no self")),
        (_, true, _, Some(_)) => quote!(Getter),
        (_, _, true, Some(_)) => quote!(Setter),
        (_, true, _, None) | (_, _, true, None) => {
            return Err(syn::Error::new_spanned(sig, "a getter or setter takes &self or &mut self"));
        }
        (.., Some(_)) => quote!(Method),
        (.., None) => quote!(Static),
    };
    let rust_name = ident.to_string();
    let base = if options.getter {
        rust_name.strip_prefix("get_").unwrap_or(&rust_name)
    } else if options.setter {
        rust_name.strip_prefix("set_").unwrap_or(&rust_name)
    } else {
        &rust_name
    };
    let js_name = options.name.clone().unwrap_or_else(|| camel(base));
    let doc = tsdoc_text(&function.attrs);

    // The closure's parameters after `cx` (and `this`), the method's arguments, the
    // class objects to take out and put back, and the parameters' names.
    let mut params = Vec::new();
    let mut args = Vec::new();
    let mut taken: Vec<(syn::Ident, syn::Ident, Type)> = Vec::new();
    let mut names = Vec::new();
    if receiver.is_some() || options.constructor {
        names.push("this".to_string());
    }
    for (index, input) in sig.inputs.iter().enumerate() {
        let syn::FnArg::Typed(typed) = input else {
            continue;
        };
        let ty = &*typed.ty;
        let name = match &*typed.pat {
            syn::Pat::Ident(pat) => pat.ident.clone(),
            _ => syn::Ident::new(&format!("arg{index}"), Span::call_site()),
        };
        match ty {
            Type::Reference(reference) if last_segment(ty).is_some_and(|segment| segment == "Cx") => {
                let _ = reference;
                args.push(quote!(&mut *cx));
                continue;
            }
            _ if last_segment(ty).is_some_and(|segment| segment == "Resolver") => {
                return Err(syn::Error::new_spanned(ty, "async methods are not supported yet"));
            }
            Type::Reference(reference) => match &*reference.elem {
                Type::Path(path) if path.path.is_ident("str") => {
                    params.push(quote!(#name: ::std::string::String));
                    args.push(quote!(&#name));
                }
                Type::Slice(slice) => {
                    let elem = &slice.elem;
                    params.push(quote!(#name: ::std::vec::Vec<#elem>));
                    if reference.mutability.is_some() {
                        args.push(quote!(&mut #name));
                    } else {
                        args.push(quote!(&#name));
                    }
                }
                elem => {
                    let held = syn::Ident::new(&format!("__held_{name}"), Span::call_site());
                    params.push(quote!(#name: ::vela::__class::Instance<#elem>));
                    if reference.mutability.is_some() {
                        args.push(quote!(&mut *#held));
                    } else {
                        args.push(quote!(&*#held));
                    }
                    taken.push((name.clone(), held, elem.clone()));
                }
            },
            ty => {
                params.push(quote!(#name: #ty));
                args.push(quote!(#name));
            }
        }
        names.push(camel(&name.to_string()));
    }
    let result: Type = match &sig.output {
        syn::ReturnType::Default => syn::parse_quote!(()),
        syn::ReturnType::Type(_, ty) => (**ty).clone(),
    };
    let checks = match kind.to_string().as_str() {
        "Getter" if !params.is_empty() => Some("a getter takes no arguments"),
        "Setter" if params.len() != 1 => Some("a setter takes one argument"),
        _ => None,
    };
    if let Some(message) = checks {
        return Err(syn::Error::new_spanned(sig, message));
    }

    // Takes each class argument out, putting back those taken before when one fails.
    let mut takes = Vec::new();
    let mut puts = Vec::new();
    let mut earlier: Vec<Tokens> = Vec::new();
    if receiver.is_some() {
        takes.push(quote! {
            #[allow(unused_mut)]
            let mut __held_this = ::vela::__class::take::<Self>(cx, this)?;
        });
        earlier.push(quote!(::vela::__class::put(cx, this, __held_this);));
    }
    for (name, held, elem) in &taken {
        let undo: Vec<Tokens> = earlier.iter().rev().cloned().collect();
        takes.push(quote! {
            #[allow(unused_mut)]
            let mut #held = match ::vela::__class::take::<#elem>(cx, #name.0) {
                ::core::result::Result::Ok(held) => held,
                ::core::result::Result::Err(error) => {
                    #(#undo)*
                    return ::core::result::Result::Err(error);
                }
            };
        });
        earlier.push(quote!(::vela::__class::put(cx, #name.0, #held);));
    }
    puts.extend(earlier.into_iter().rev());
    let call = match receiver {
        Some(true) => quote!(Self::#ident(&mut *__held_this, #(#args),*)),
        Some(false) => quote!(Self::#ident(&*__held_this, #(#args),*)),
        None => quote!(Self::#ident(#(#args),*)),
    };
    let this = (receiver.is_some() || options.constructor).then(|| quote!(this: ::vela::JsValue,));
    let closure = if options.constructor {
        quote! {
            |cx: &mut ::vela::Cx<'_>, #this #(#params),*| -> ::core::result::Result<(), ::vela::Throw> {
                #(#takes)*
                let __result = #call;
                #(#puts)*
                ::vela::__class::construct::<Self, _>(cx, this, __result)
            }
        }
    } else {
        quote! {
            |cx: &mut ::vela::Cx<'_>, #this #(#params),*| -> ::core::result::Result<#result, ::vela::Throw> {
                #(#takes)*
                let __result = #call;
                #(#puts)*
                ::core::result::Result::Ok(__result)
            }
        }
    };
    Ok(quote! {
        ::vela::Member::new(
            ::vela::MemberKind::#kind,
            #js_name,
            ::vela::Export::new(#js_name, #closure).params(&[#(#names),*]).doc(#doc),
        )
    })
}

/// The last path segment of `ty`, through references.
fn last_segment(ty: &Type) -> Option<String> {
    match ty {
        Type::Reference(reference) => last_segment(&reference.elem),
        Type::Path(path) => path
            .path
            .segments
            .last()
            .map(|segment| segment.ident.to_string()),
        _ => None,
    }
}

/// The doc comment's text.
fn tsdoc_text(attrs: &[Attribute]) -> String {
    attrs
        .iter()
        .filter(|attr| attr.path().is_ident("doc"))
        .filter_map(|attr| match &attr.meta {
            syn::Meta::NameValue(pair) => match &pair.value {
                syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(text),
                    ..
                }) => Some(text.value().trim().to_string()),
                _ => None,
            },
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Removes the `#[vela(..)]` attributes, which only this macro reads.
fn strip(input: &mut DeriveInput) {
    let keep = |attr: &Attribute| !attr.path().is_ident("vela");
    match &mut input.data {
        Data::Struct(data) => data
            .fields
            .iter_mut()
            .for_each(|field| field.attrs.retain(keep)),
        Data::Enum(data) => {
            for variant in &mut data.variants {
                variant.attrs.retain(keep);
                variant
                    .fields
                    .iter_mut()
                    .for_each(|field| field.attrs.retain(keep));
            }
        }
        Data::Union(_) => {}
    }
}

#[derive(Default)]
struct Options {
    rename: Option<String>,
    rename_all: Option<String>,
    tag: Option<String>,
    skip: bool,
}

impl Options {
    fn parse(&mut self, meta: syn::meta::ParseNestedMeta<'_>) -> syn::Result<()> {
        if meta.path.is_ident("skip") {
            self.skip = true;
            return Ok(());
        }
        let value: LitStr = meta.value()?.parse()?;
        if meta.path.is_ident("rename") || meta.path.is_ident("name") {
            self.rename = Some(value.value());
        } else if meta.path.is_ident("rename_all") {
            match value.value().as_str() {
                "camelCase" | "none" => self.rename_all = Some(value.value()),
                _ => {
                    return Err(meta.error("rename_all is \"camelCase\" (the default) or \"none\""));
                }
            }
        } else if meta.path.is_ident("tag") {
            self.tag = Some(value.value());
        } else {
            return Err(meta.error("expected rename, rename_all, tag, skip, input or output"));
        }
        Ok(())
    }
}

/// The options in an item's `#[vela(..)]` attributes.
fn options(attrs: &[Attribute]) -> syn::Result<Options> {
    let mut options = Options::default();
    for attr in attrs.iter().filter(|attr| attr.path().is_ident("vela")) {
        attr.parse_nested_meta(|meta| options.parse(meta))?;
    }
    Ok(options)
}

/// The doc comment, as TSDoc lines at `indent`.
fn tsdoc(attrs: &[Attribute], indent: &str) -> String {
    let lines: Vec<String> = attrs
        .iter()
        .filter(|attr| attr.path().is_ident("doc"))
        .filter_map(|attr| match &attr.meta {
            syn::Meta::NameValue(pair) => match &pair.value {
                syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(text),
                    ..
                }) => Some(text.value().trim().to_string()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    match lines.as_slice() {
        [] => String::new(),
        [line] => format!("{indent}/** {line} */\n"),
        lines => {
            let mut doc = format!("{indent}/**\n");
            for line in lines {
                doc.push_str(&format!("{indent} * {line}\n").replace(" * \n", " *\n"));
            }
            doc.push_str(&format!("{indent} */\n"));
            doc
        }
    }
}

fn camel(name: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for (i, ch) in name.trim_start_matches("r#").chars().enumerate() {
        if ch == '_' && i > 0 {
            upper = true;
        } else if upper {
            out.extend(ch.to_uppercase());
            upper = false;
        } else {
            out.push(ch);
        }
    }
    out
}

/// `name` as a property name in TypeScript: quoted unless it is an identifier.
fn property(name: &str) -> String {
    let identifier = name
        .chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_' || c == '$')
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '$');
    if identifier {
        name.to_string()
    } else {
        format!("{name:?}")
    }
}

/// The `T` of `Option<T>`.
fn option_inner(ty: &Type) -> Option<&Type> {
    let Type::Path(path) = ty else { return None };
    let segment = path.path.segments.last()?;
    if segment.ident != "Option" {
        return None;
    }
    let PathArguments::AngleBracketed(args) = &segment.arguments else {
        return None;
    };
    match args.args.first()? {
        GenericArgument::Type(inner) => Some(inner),
        _ => None,
    }
}

struct Field {
    member: Tokens,
    js: String,
    ty: Type,
    skip: bool,
    doc: String,
}

fn named_fields(fields: &syn::FieldsNamed, rename_all: Option<&str>) -> syn::Result<Vec<Field>> {
    fields
        .named
        .iter()
        .map(|field| {
            let options = options(&field.attrs)?;
            let ident = field.ident.clone().expect("named");
            let rust = ident.to_string();
            let js = options.rename.unwrap_or_else(|| match rename_all {
                Some("none") => rust.trim_start_matches("r#").to_string(),
                _ => camel(&rust),
            });
            Ok(Field {
                member: quote!(#ident),
                js,
                ty: field.ty.clone(),
                skip: options.skip,
                doc: tsdoc(&field.attrs, "  "),
            })
        })
        .collect()
}

/// What the generated code calls, from `vela`.
fn krate() -> Tokens {
    quote!(::vela::__derive)
}

/// The TypeScript type of `ty` (through `FromJs` when the type converts from JavaScript).
fn ts_of(ty: &Type, which: Which) -> Tokens {
    let v = krate();
    match which {
        Which::Into => quote!(<#ty as #v::IntoJs>::ts_type(d)),
        _ => quote!(<#ty as #v::FromJs>::ts_type(d)),
    }
}

/// The interface lines of `fields`, made at run time (the field types' TypeScript), and
/// the format arguments for them.
fn interface_lines(fields: &[Field], which: Which, indent: &str) -> (String, Vec<Tokens>) {
    let mut format = String::new();
    let mut args = Vec::new();
    for field in fields.iter().filter(|field| !field.skip) {
        let (optional, ty) = match option_inner(&field.ty) {
            Some(inner) => ("?", inner.clone()),
            None => ("", field.ty.clone()),
        };
        format.push_str(
            &field
                .doc
                .replace('{', "{{")
                .replace('}', "}}")
                .replace("\n  ", &format!("\n{indent}")),
        );
        format.push_str(&format!(
            "{indent}{}{optional}: {{}};\n",
            property(&field.js).replace('{', "{{").replace('}', "}}")
        ));
        args.push(ts_of(&ty, which));
    }
    (format, args)
}

fn expand(input: &DeriveInput, options: &Options, which: Which) -> syn::Result<Tokens> {
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            "#[vela::object] does not support generic types yet",
        ));
    }
    let name = &input.ident;
    let ts_name = options.rename.clone().unwrap_or_else(|| name.to_string());
    let doc = tsdoc(&input.attrs, "");
    let v = krate();
    let (from, into, declaration) = match &input.data {
        Data::Struct(data) => match &data.fields {
            Fields::Named(fields) => {
                let fields = named_fields(fields, options.rename_all.as_deref())?;
                struct_named(&fields, which, &ts_name, &doc)
            }
            Fields::Unnamed(fields) if fields.unnamed.len() == 1 => {
                let ty = &fields.unnamed[0].ty;
                let ts = ts_of(ty, which);
                (
                    quote!(Ok(Self(<#ty as #v::FromJs>::from_js(cx, value)?))),
                    quote!(#v::IntoJs::into_js(self.0, cx)),
                    quote!({
                        let inner = #ts;
                        d.add(#ts_name, |_| format!("{}type {} = {};", #doc, #ts_name, inner));
                    }),
                )
            }
            Fields::Unnamed(fields) => {
                let types: Vec<&Type> = fields.unnamed.iter().map(|field| &field.ty).collect();
                let indexes: Vec<syn::Index> = (0..types.len()).map(syn::Index::from).collect();
                let tuple = quote!((#(#types,)*));
                let ts = ts_of(&syn::parse2(tuple.clone())?, which);
                (
                    quote!({
                        let items = <#tuple as #v::FromJs>::from_js(cx, value)?;
                        Ok(Self(#(items.#indexes),*))
                    }),
                    quote!(#v::IntoJs::into_js((#(self.#indexes,)*), cx)),
                    quote!({
                        let inner = #ts;
                        d.add(#ts_name, |_| format!("{}type {} = {};", #doc, #ts_name, inner));
                    }),
                )
            }
            Fields::Unit => (
                quote!(Ok(Self)),
                quote!(Ok(cx.null())),
                quote!(d.add(#ts_name, |_| format!("{}type {} = null;", #doc, #ts_name))),
            ),
        },
        Data::Enum(data) => enumeration(data, options, which, &ts_name, &doc)?,
        Data::Union(_) => {
            return Err(syn::Error::new(
                Span::call_site(),
                "#[vela::object] does not support unions",
            ));
        }
    };
    let ts_type = quote! {
        fn ts_type(d: &mut #v::Declarations) -> ::std::string::String {
            #declaration
            ::std::string::String::from(#ts_name)
        }
    };
    let from_impl = (which != Which::Into).then(|| {
        quote! {
            impl #v::FromJs for #name {
                #[allow(unused_variables)]
                fn from_js(cx: &mut #v::Cx<'_>, value: #v::JsValue) -> ::std::result::Result<Self, #v::Throw> {
                    #from
                }
                #ts_type
            }
        }
    });
    let into_impl = (which != Which::From).then(|| {
        quote! {
            impl #v::IntoJs for #name {
                fn into_js(self, cx: &mut #v::Cx<'_>) -> ::std::result::Result<#v::JsValue, #v::Throw> {
                    #into
                }
                #ts_type
            }
        }
    });
    Ok(quote! {
        const _: () = {
            #from_impl
            #into_impl
        };
    })
}

/// Static keys for `names`, as `KEYS_<suffix>`.
fn keys(names: &[String], suffix: &str) -> (syn::Ident, Tokens) {
    let v = krate();
    let ident = format_ident!("KEYS_{}", suffix);
    let count = names.len();
    (
        ident.clone(),
        quote!(static #ident: [#v::Key; #count] = [#(#v::Key::new(#names)),*];),
    )
}

/// Reads `fields` from `object` with `keys` into `constructor { .. }`.
fn read_fields(fields: &[Field], keys: &syn::Ident, constructor: Tokens) -> Tokens {
    let v = krate();
    let mut index = 0usize;
    let inits = fields.iter().map(|field| {
        let member = &field.member;
        let ty = &field.ty;
        if field.skip {
            return quote!(#member: ::std::default::Default::default());
        }
        let what = field.js.clone();
        let i = index;
        index += 1;
        quote! {
            #member: {
                let item = cx.get_key(object, &#keys[#i])?;
                <#ty as #v::FromJs>::from_js(cx, item)
                    .map_err(|thrown| #v::located(thrown, #v::At::Property(::std::string::String::from(#what))))?
            }
        }
    });
    quote!(#constructor { #(#inits),* })
}

/// Writes the fields bound as `f_<member>` to `object` with `keys`.
fn write_fields(fields: &[Field], keys: &syn::Ident) -> Tokens {
    let v = krate();
    let writes = fields
        .iter()
        .filter(|field| !field.skip)
        .enumerate()
        .map(|(i, field)| {
            let binding = binding(&field.member);
            quote! {
                let item = #v::IntoJs::into_js(#binding, cx)?;
                cx.set_key(object, &#keys[#i], item)?;
            }
        });
    quote!(#(#writes)*)
}

fn binding(member: &Tokens) -> syn::Ident {
    format_ident!("f_{}", member.to_string().trim_start_matches("r#"))
}

fn struct_named(
    fields: &[Field],
    which: Which,
    ts_name: &str,
    doc: &str,
) -> (Tokens, Tokens, Tokens) {
    let v = krate();
    let names: Vec<String> = fields
        .iter()
        .filter(|f| !f.skip)
        .map(|f| f.js.clone())
        .collect();
    let (keys, statics) = keys(&names, "FIELDS");
    let read = read_fields(fields, &keys, quote!(Self));
    let members: Vec<&Tokens> = fields.iter().map(|field| &field.member).collect();
    let bindings: Vec<syn::Ident> = members.iter().map(|member| binding(member)).collect();
    let write = write_fields(fields, &keys);
    let count = names.len();
    let (format, args) = interface_lines(fields, which, "  ");
    let format = format!("{{}}interface {{}} {{{{\n{format}}}}}");
    (
        quote! {
            #statics
            let ::std::option::Option::Some(object) = cx.as_object(value)? else {
                return ::std::result::Result::Err(#v::expected(cx, "of type object", value));
            };
            ::std::result::Result::Ok(#read)
        },
        quote! {
            #statics
            #[allow(unused_variables)]
            let Self { #(#members: #bindings),* } = self;
            let object = cx.new_object_with(#count)?;
            #write
            ::std::result::Result::Ok(object.into())
        },
        quote! {
            d.add(#ts_name, |d| format!(#format, #doc, #ts_name, #(#args),*));
        },
    )
}

fn enumeration(
    data: &syn::DataEnum,
    options: &Options,
    which: Which,
    ts_name: &str,
    doc: &str,
) -> syn::Result<(Tokens, Tokens, Tokens)> {
    let v = krate();
    let names = data
        .variants
        .iter()
        .map(|variant| {
            Ok(options_of(variant)?
                .rename
                .unwrap_or_else(|| variant.ident.to_string()))
        })
        .collect::<syn::Result<Vec<String>>>()?;
    let idents: Vec<&syn::Ident> = data.variants.iter().map(|variant| &variant.ident).collect();
    if data
        .variants
        .iter()
        .all(|variant| matches!(variant.fields, Fields::Unit))
    {
        let expected = format!(
            "one of {}",
            names
                .iter()
                .map(|name| format!("{name:?}"))
                .collect::<Vec<_>>()
                .join(", ")
        );
        let union = names
            .iter()
            .map(|name| format!("{name:?}"))
            .collect::<Vec<_>>()
            .join(" | ");
        let declaration = format!("{doc}type {ts_name} = {union};");
        return Ok((
            quote! {
                let text = match cx.as_string(value)? {
                    ::std::option::Option::Some(text) => cx.to_rust_string(text)?,
                    ::std::option::Option::None => return ::std::result::Result::Err(#v::expected(cx, #expected, value)),
                };
                match text.as_str() {
                    #(#names => ::std::result::Result::Ok(Self::#idents),)*
                    _ => ::std::result::Result::Err(#v::expected(cx, #expected, value)),
                }
            },
            quote! {
                let name = match self { #(Self::#idents => #names,)* };
                ::std::result::Result::Ok(cx.string(name)?.into())
            },
            quote!(d.add(#ts_name, |_| ::std::string::String::from(#declaration));),
        ));
    }
    let tag = options.tag.clone().unwrap_or_else(|| "type".into());
    let (tag_keys, tag_static) = keys(std::slice::from_ref(&tag), "TAG");
    let mut reads = Vec::new();
    let mut writes = Vec::new();
    let mut members = Vec::new();
    let mut member_args = Vec::new();
    for (index, variant) in data.variants.iter().enumerate() {
        let ident = &variant.ident;
        let name = &names[index];
        let suffix = format!("V{index}");
        let header = format!("{{ {}: {:?}", property(&tag), name);
        match &variant.fields {
            Fields::Unit => {
                reads.push(quote!(#name => ::std::result::Result::Ok(Self::#ident),));
                writes.push(quote!(Self::#ident => {}));
                members.push(format!("{header} }}"));
                member_args.push(Vec::new());
            }
            Fields::Named(fields) => {
                let fields = named_fields(fields, options.rename_all.as_deref())?;
                let field_names: Vec<String> = fields
                    .iter()
                    .filter(|f| !f.skip)
                    .map(|f| f.js.clone())
                    .collect();
                let (keys, statics) = keys(&field_names, &suffix);
                let read = read_fields(&fields, &keys, quote!(Self::#ident));
                let write = write_fields(&fields, &keys);
                let bound: Vec<&Tokens> = fields.iter().map(|f| &f.member).collect();
                let bindings: Vec<syn::Ident> = bound.iter().map(|m| binding(m)).collect();
                reads.push(quote!(#name => { #statics ::std::result::Result::Ok(#read) }));
                writes.push(quote!(Self::#ident { #(#bound: #bindings),* } => { #statics #write }));
                let (format, args) = interface_lines(&fields, which, "");
                let inline = format.replace(";\n", "; ").trim_end().to_string();
                members.push(format!("{header}; {inline} }}"));
                member_args.push(args);
            }
            Fields::Unnamed(fields) => {
                let types: Vec<&Type> = fields.unnamed.iter().map(|field| &field.ty).collect();
                let (keys, statics) = keys(&["value".to_string()], &suffix);
                let value_ty: Type = if types.len() == 1 {
                    types[0].clone()
                } else {
                    syn::parse2(quote!((#(#types,)*)))?
                };
                let bindings: Vec<syn::Ident> =
                    (0..types.len()).map(|i| format_ident!("f_{}", i)).collect();
                let rebuild = if types.len() == 1 {
                    quote!(Self::#ident(item))
                } else {
                    let indexes: Vec<syn::Index> = (0..types.len()).map(syn::Index::from).collect();
                    quote!(Self::#ident(#(item.#indexes),*))
                };
                let pack = if types.len() == 1 {
                    quote!(#(#bindings)*)
                } else {
                    quote!((#(#bindings,)*))
                };
                reads.push(quote!(#name => {
                    #statics
                    let item = cx.get_key(object, &#keys[0])?;
                    let item = <#value_ty as #v::FromJs>::from_js(cx, item)
                        .map_err(|thrown| #v::located(thrown, #v::At::Property(::std::string::String::from("value"))))?;
                    ::std::result::Result::Ok(#rebuild)
                }));
                writes.push(quote!(Self::#ident(#(#bindings),*) => {
                    #statics
                    let item = #v::IntoJs::into_js(#pack, cx)?;
                    cx.set_key(object, &#keys[0], item)?;
                }));
                members.push(format!("{header}; value: {{}} }}"));
                member_args.push(vec![ts_of(&value_ty, which)]);
            }
        }
    }
    let tags: Vec<&String> = names.iter().collect();
    let expected_tag = format!(
        "one of {}",
        names
            .iter()
            .map(|name| format!("{name:?}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let tag_what = tag.clone();
    let mut format = String::from("{}type {} =");
    let mut args = Vec::new();
    for (member, member_args) in members.iter().zip(member_args) {
        format.push_str(&format!(
            "\n  | {}",
            member
                .replace('{', "{{")
                .replace('}', "}}")
                .replace("{{}}", "{}")
        ));
        args.extend(member_args);
    }
    format.push(';');
    Ok((
        quote! {
            #tag_static
            let ::std::option::Option::Some(object) = cx.as_object(value)? else {
                return ::std::result::Result::Err(#v::expected(cx, "of type object", value));
            };
            let tag = cx.get_key(object, &#tag_keys[0])?;
            let tag = match cx.as_string(tag)? {
                ::std::option::Option::Some(text) => cx.to_rust_string(text)?,
                ::std::option::Option::None => {
                    return ::std::result::Result::Err(#v::located(#v::expected(cx, #expected_tag, tag), #v::At::Property(::std::string::String::from(#tag_what))));
                }
            };
            match tag.as_str() {
                #(#reads)*
                _ => {
                    let tag = cx.string(&tag)?.into();
                    ::std::result::Result::Err(#v::located(#v::expected(cx, #expected_tag, tag), #v::At::Property(::std::string::String::from(#tag_what))))
                }
            }
        },
        quote! {
            #tag_static
            let object = cx.new_object_with(4)?;
            let tag = match &self { #(Self::#idents { .. } => #tags,)* };
            let tag = cx.string(tag)?;
            cx.set_key(object, &#tag_keys[0], tag)?;
            match self { #(#writes)* }
            ::std::result::Result::Ok(object.into())
        },
        quote! {
            d.add(#ts_name, |d| format!(#format, #doc, #ts_name, #(#args),*));
        },
    ))
}

fn options_of(variant: &syn::Variant) -> syn::Result<Options> {
    options(&variant.attrs)
}
