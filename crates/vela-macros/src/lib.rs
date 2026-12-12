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
    match function_export(&function, options) {
        Ok(export) => {
            let ident = &function.sig.ident;
            let vis = &function.vis;
            quote! {
                #function
                #[doc(hidden)]
                #vis mod #ident {
                    #[allow(unused_imports)]
                    use super::*;
                    pub fn export() -> ::vela::Export {
                        #export
                    }
                }
            }
            .into()
        }
        Err(error) => {
            let error = error.into_compile_error();
            quote!(#function #error).into()
        }
    }
}

/// The `Export` a `#[vela::function]` registers.
fn function_export(function: &syn::ItemFn, options: Options) -> syn::Result<Tokens> {
    let sig = &function.sig;
    let ident = &sig.ident;
    let name = options.rename.unwrap_or_else(|| camel(&ident.to_string()));
    if let Some(receiver) = sig.receiver() {
        return Err(syn::Error::new_spanned(receiver, "#[vela::function] is for free functions, not methods"));
    }
    if !sig.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(&sig.generics, "#[vela::function] does not take generic functions"));
    }
    let future = sig.asyncness.is_some();
    let lowered = lower(sig.inputs.iter(), future)?;
    let doc = tsdoc_text(&function.attrs);
    let names = &lowered.names;
    let call = {
        let args = &lowered.args;
        quote!(super::#ident(#(#args),*))
    };
    let export = if !lowered.needs_closure {
        let new = if future || lowered.resolver.is_some() { quote!(new_async) } else { quote!(new) };
        quote!(::vela::Export::#new(#name, super::#ident))
    } else {
        let result: Type = match &sig.output {
            syn::ReturnType::Default => syn::parse_quote!(()),
            syn::ReturnType::Type(_, ty) => (**ty).clone(),
        };
        let params = &lowered.params;
        if future {
            let body = future_body(&lowered, None, call);
            quote!(::vela::Export::new_async(#name, |cx: &mut ::vela::Cx<'_>, #(#params),*| { #body }))
        } else if let Some((resolver, ty)) = &lowered.resolver {
            let body = sync_body(&lowered, &[], call, quote!(::core::result::Result::Ok(())));
            quote!(::vela::Export::new_async(#name, |cx: &mut ::vela::Cx<'_>, #(#params,)* #resolver: #ty| -> ::core::result::Result<(), ::vela::Throw> { #body }))
        } else {
            let body = sync_body(&lowered, &[], call, quote!(::core::result::Result::Ok(__result)));
            quote!(::vela::Export::new(#name, |cx: &mut ::vela::Cx<'_>, #(#params),*| -> ::core::result::Result<#result, ::vela::Throw> { #body }))
        }
    };
    Ok(quote!(#export.params(&[#(#names),*]).doc(#doc)))
}

/// What a function's or method's parameters become in the closure that wraps it: the
/// closure's parameters (after `cx` and `this`), the call's arguments, and the work
/// before and after the call.
#[derive(Default)]
struct Lowered {
    params: Vec<Tokens>,
    args: Vec<Tokens>,
    names: Vec<String>,
    /// Class objects borrowed for the call: (argument, the taken box, its class).
    taken: Vec<(Tokens, syn::Ident, Type)>,
    /// Elements copied before the call (`&[T]` that cannot be borrowed in place).
    copies: Vec<Tokens>,
    /// Elements borrowed in place: (argument, local, mutable).
    borrows: Vec<(syn::Ident, syn::Ident, bool)>,
    /// Copies written back after the call (`&mut [T]` copied).
    write_backs: Vec<Tokens>,
    /// The `Resolver` parameter, last.
    resolver: Option<(syn::Ident, Type)>,
    /// Whether a plain call (`Export::new(name, f)`) cannot take the parameters as they are.
    needs_closure: bool,
}

/// What typed arrays hold: `&[T]` and `&mut [T]` of these are typed arrays.
const ELEMENTS: [&str; 10] = ["u8", "i8", "u16", "i16", "u32", "i32", "f32", "f64", "i64", "u64"];

fn is_cx(ty: &Type) -> bool {
    matches!(ty, Type::Reference(_)) && last_segment(ty).is_some_and(|segment| segment == "Cx")
}

fn is_resolver(ty: &Type) -> bool {
    last_segment(ty).is_some_and(|segment| segment == "Resolver")
}

/// `&[T]` or `&mut [T]` of a typed array element: `T`, and whether it is `mut`.
fn element_slice(ty: &Type) -> Option<(Type, bool)> {
    let Type::Reference(reference) = ty else { return None };
    let Type::Slice(slice) = &*reference.elem else { return None };
    let Type::Path(path) = &*slice.elem else { return None };
    let ident = path.path.get_ident()?.to_string();
    ELEMENTS
        .contains(&ident.as_str())
        .then(|| ((*slice.elem).clone(), reference.mutability.is_some()))
}

/// Lowers `inputs` (the receiver skipped). `future`: the call returns a future, which
/// cannot hold `cx` or borrows, so typed array elements are copied into it.
fn lower<'a>(inputs: impl Iterator<Item = &'a syn::FnArg>, future: bool) -> syn::Result<Lowered> {
    let typed: Vec<&syn::PatType> = inputs
        .filter_map(|input| match input {
            syn::FnArg::Typed(typed) => Some(typed),
            syn::FnArg::Receiver(_) => None,
        })
        .collect();
    let has_cx = typed.iter().any(|typed| is_cx(&typed.ty));
    let slices: Vec<bool> = typed.iter().filter_map(|typed| element_slice(&typed.ty).map(|(_, m)| m)).collect();
    let mutable = slices.iter().filter(|&&m| m).count();
    // In place: the borrows come from `cx`, so nothing else may use it, and a `&mut`
    // borrow must be the only one.
    let in_place = !future && !has_cx && (mutable == 0 || slices.len() == 1);
    let mut out = Lowered::default();
    for (index, typed) in typed.iter().enumerate() {
        let ty = &*typed.ty;
        let name = match &*typed.pat {
            syn::Pat::Ident(pat) => pat.ident.clone(),
            _ => format_ident!("arg{}", index),
        };
        if is_cx(ty) {
            if future {
                return Err(syn::Error::new_spanned(ty, "an async function cannot take &mut Cx: its future outlives the call"));
            }
            out.args.push(quote!(&mut *cx));
            if index > 0 {
                out.needs_closure = true;
            }
            continue;
        }
        if is_resolver(ty) {
            if future {
                return Err(syn::Error::new_spanned(ty, "an async function returns its result: it takes no Resolver"));
            }
            out.resolver = Some((name.clone(), ty.clone()));
            out.args.push(quote!(#name));
            continue;
        }
        if let Some((elem, mutable)) = element_slice(ty) {
            out.needs_closure = true;
            if future && mutable {
                return Err(syn::Error::new_spanned(
                    ty,
                    "an async function cannot write to a typed array (&mut [T]): its elements are copied into the future",
                ));
            }
            let local = format_ident!("__elements_{}", name);
            out.params.push(quote!(#name: ::vela::TypedArray<#elem>));
            if in_place {
                out.borrows.push((name.clone(), local.clone(), mutable));
                out.args.push(quote!(#local));
            } else {
                out.copies.push(quote! {
                    #[allow(unused_mut)]
                    let mut #local: ::std::vec::Vec<#elem> = cx.slice(#name)?.to_vec();
                });
                if mutable {
                    out.args.push(quote!(&mut #local));
                    out.write_backs.push(quote!(cx.slice_mut(#name)?.copy_from_slice(&#local);));
                } else {
                    out.args.push(quote!(&#local));
                }
            }
        } else if let Type::Reference(reference) = ty {
            match &*reference.elem {
                Type::Path(path) if path.path.is_ident("str") => {
                    // `&str` first is read in place by `Export::new` itself.
                    if index > 0 || has_cx {
                        out.needs_closure = true;
                    }
                    out.params.push(quote!(#name: ::std::string::String));
                    out.args.push(quote!(&#name));
                }
                Type::Slice(slice) => {
                    out.needs_closure = true;
                    let elem = &slice.elem;
                    out.params.push(quote!(#name: ::std::vec::Vec<#elem>));
                    if reference.mutability.is_some() {
                        out.args.push(quote!(&mut #name));
                    } else {
                        out.args.push(quote!(&#name));
                    }
                }
                elem => {
                    if future {
                        return Err(syn::Error::new_spanned(
                            ty,
                            "an async function cannot borrow a class object: take what it needs from it first",
                        ));
                    }
                    out.needs_closure = true;
                    let held = format_ident!("__held_{}", name);
                    out.params.push(quote!(#name: ::vela::__class::Instance<#elem>));
                    if reference.mutability.is_some() {
                        out.args.push(quote!(&mut *#held));
                    } else {
                        out.args.push(quote!(&*#held));
                    }
                    out.taken.push((quote!(#name.0), held, elem.clone()));
                }
            }
        } else {
            out.params.push(quote!(#name: #ty));
            out.args.push(quote!(#name));
        }
        out.names.push(camel(&name.to_string()));
    }
    Ok(out)
}

/// A synchronous call's body: copies, takes (`first`, then the class arguments), in-place
/// borrows, the call, puts, write-backs, then `finish` (with `__result` bound).
fn sync_body(lowered: &Lowered, first: &[(Tokens, syn::Ident, Type)], call: Tokens, finish: Tokens) -> Tokens {
    let copies = &lowered.copies;
    let mut takes = Vec::new();
    let mut earlier: Vec<Tokens> = Vec::new();
    for (value, held, class) in first.iter().chain(&lowered.taken) {
        let undo: Vec<Tokens> = earlier.iter().rev().cloned().collect();
        takes.push(quote! {
            #[allow(unused_mut)]
            let mut #held = match ::vela::__class::take::<#class>(cx, #value) {
                ::core::result::Result::Ok(held) => held,
                ::core::result::Result::Err(error) => {
                    #(#undo)*
                    return ::core::result::Result::Err(error);
                }
            };
        });
        earlier.push(quote!(::vela::__class::put(cx, #value, #held);));
    }
    let undo: Vec<Tokens> = earlier.iter().rev().cloned().collect();
    let borrows: Vec<Tokens> = lowered
        .borrows
        .iter()
        .map(|(name, local, mutable)| {
            let get = if *mutable { quote!(slice_mut) } else { quote!(slice) };
            quote! {
                let #local = match cx.#get(#name) {
                    ::core::result::Result::Ok(elements) => elements,
                    ::core::result::Result::Err(error) => {
                        #(#undo)*
                        return ::core::result::Result::Err(error);
                    }
                };
            }
        })
        .collect();
    let write_backs = &lowered.write_backs;
    quote! {
        #(#copies)*
        #(#takes)*
        #(#borrows)*
        #[allow(clippy::let_unit_value)]
        let __result = #call;
        #(#undo)*
        #(#write_backs)*
        #finish
    }
}

/// An async call's body: the closure returns a future that settles with the call's
/// output. `this`: the class whose `this` is cloned into the future.
fn future_body(lowered: &Lowered, this: Option<&Type>, call: Tokens) -> Tokens {
    let copies = &lowered.copies;
    let clone = this.map(|class| {
        quote! {
            let __this: #class = {
                let held = ::vela::__class::take::<#class>(cx, this)?;
                let copy = ::core::clone::Clone::clone(&*held);
                ::vela::__class::put(cx, this, held);
                copy
            };
        }
    });
    quote! {
        #[allow(clippy::redundant_closure_call)]
        let __ready = (|| -> ::core::result::Result<_, ::vela::Throw> {
            #(#copies)*
            #clone
            ::core::result::Result::Ok(async move { #call.await })
        })();
        async move {
            match __ready {
                ::core::result::Result::Ok(future) => ::core::result::Result::<_, ::vela::Throw>::Ok(future.await),
                ::core::result::Result::Err(error) => ::core::result::Result::Err(error),
            }
        }
    }
}

/// A struct whose values JavaScript holds as objects of a class: see the crate's
/// documentation. A generic class's type parameters must be `'static`; register each
/// instance under a name of its own (`module.class_as::<Stack<f64>>("NumberStack")`).
#[proc_macro_attribute]
pub fn class(args: TokenStream, item: TokenStream) -> TokenStream {
    let mut options = Options::default();
    let parser = syn::meta::parser(|meta| options.parse(meta));
    parse_macro_input!(args with parser);
    let input = parse_macro_input!(item as DeriveInput);
    let generics = match static_generics(&input.generics, "a class") {
        Ok(generics) => generics,
        Err(error) => {
            let error = error.into_compile_error();
            return quote!(#input #error).into();
        }
    };
    let ident = &input.ident;
    let name = options.rename.unwrap_or_else(|| ident.to_string());
    let doc = tsdoc_text(&input.attrs);
    let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();
    quote! {
        #input
        impl #impl_generics ::vela::HostClass for #ident #ty_generics #where_clause {
            const NAME: &'static str = #name;
            const DOC: &'static str = #doc;
        }
        impl #impl_generics ::vela::IntoJs for #ident #ty_generics #where_clause {
            fn into_js(self, cx: &mut ::vela::Cx<'_>) -> ::core::result::Result<::vela::JsValue, ::vela::Throw> {
                ::vela::__class::into_js(self, cx)
            }
            fn ts_type(d: &mut ::vela::Declarations) -> ::std::string::String {
                ::vela::__class::ts_name::<Self>(d)
            }
        }
    }
    .into()
}

/// `generics` with every type parameter bound `'static` (a class's value is `Any`);
/// lifetimes and constants are refused.
fn static_generics(generics: &syn::Generics, what: &str) -> syn::Result<syn::Generics> {
    let mut generics = generics.clone();
    let mut params = Vec::new();
    for param in &generics.params {
        match param {
            syn::GenericParam::Type(param) => params.push(param.ident.clone()),
            other => {
                return Err(syn::Error::new_spanned(
                    other,
                    format!("{what} takes type parameters only: it cannot borrow, and constants are not supported"),
                ));
            }
        }
    }
    let where_clause = generics.make_where_clause();
    for param in params {
        where_clause.predicates.push(syn::parse_quote!(#param: 'static));
    }
    Ok(generics)
}

/// The constructor, methods and accessors of a `#[vela::class]`: its `pub` functions.
/// See the crate's documentation.
#[proc_macro_attribute]
pub fn methods(_args: TokenStream, item: TokenStream) -> TokenStream {
    let mut block = parse_macro_input!(item as syn::ItemImpl);
    match members(&mut block) {
        Ok((members, generics)) => {
            let self_ty = &block.self_ty;
            let (impl_generics, _, where_clause) = generics.split_for_impl();
            quote! {
                #block
                impl #impl_generics ::vela::Methods for #self_ty #where_clause {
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
fn members(block: &mut syn::ItemImpl) -> syn::Result<(Vec<Tokens>, syn::Generics)> {
    let generics = static_generics(&block.generics, "a class")?;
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
    Ok((members, generics))
}

/// The `Member` for `function`.
fn member(function: &syn::ImplItemFn, options: &MemberOptions) -> syn::Result<Tokens> {
    let sig = &function.sig;
    let ident = &sig.ident;
    let future = sig.asyncness.is_some();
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
    if future {
        if options.constructor || options.getter || options.setter {
            return Err(syn::Error::new_spanned(sig, "a constructor, getter or setter cannot be async"));
        }
        if receiver == Some(true) {
            return Err(syn::Error::new_spanned(
                sig,
                "an async method takes &self, cloned into its future (the class must be Clone): \
                 keep state it changes behind an Rc<RefCell<..>> or a Cell",
            ));
        }
    }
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

    let lowered = lower(sig.inputs.iter(), future)?;
    let mut names = Vec::new();
    if receiver.is_some() || options.constructor {
        names.push("this".to_string());
    }
    names.extend(lowered.names.iter().cloned());
    let params = &lowered.params;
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
    let args = &lowered.args;
    let this = (receiver.is_some() || options.constructor).then(|| quote!(this: ::vela::JsValue,));
    let export = if future {
        let call = match receiver {
            Some(_) => quote!(Self::#ident(&__this, #(#args),*)),
            None => quote!(Self::#ident(#(#args),*)),
        };
        let self_ty: Type = syn::parse_quote!(Self);
        let body = future_body(&lowered, receiver.map(|_| &self_ty), call);
        quote!(::vela::Export::new_async(#js_name, |cx: &mut ::vela::Cx<'_>, #this #(#params),*| { #body }))
    } else {
        let call = match receiver {
            Some(true) => quote!(Self::#ident(&mut *__held_this, #(#args),*)),
            Some(false) => quote!(Self::#ident(&*__held_this, #(#args),*)),
            None => quote!(Self::#ident(#(#args),*)),
        };
        let first: Vec<(Tokens, syn::Ident, Type)> = receiver
            .map(|_| (quote!(this), format_ident!("__held_this"), syn::parse_quote!(Self)))
            .into_iter()
            .collect();
        if options.constructor {
            let body = sync_body(&lowered, &first, call, quote!(::vela::__class::construct::<Self, _>(cx, this, __result)));
            quote!(::vela::Export::new(#js_name, |cx: &mut ::vela::Cx<'_>, #this #(#params),*| -> ::core::result::Result<(), ::vela::Throw> { #body }))
        } else if let Some((resolver, ty)) = &lowered.resolver {
            let body = sync_body(&lowered, &first, call, quote!(::core::result::Result::Ok(())));
            quote!(::vela::Export::new_async(#js_name, |cx: &mut ::vela::Cx<'_>, #this #(#params,)* #resolver: #ty| -> ::core::result::Result<(), ::vela::Throw> { #body }))
        } else {
            let body = sync_body(&lowered, &first, call, quote!(::core::result::Result::Ok(__result)));
            quote!(::vela::Export::new(#js_name, |cx: &mut ::vela::Cx<'_>, #this #(#params),*| -> ::core::result::Result<#result, ::vela::Throw> { #body }))
        }
    };
    Ok(quote! {
        ::vela::Member::new(
            ::vela::MemberKind::#kind,
            #js_name,
            #export.params(&[#(#names),*]).doc(#doc),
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

/// The type parameters of a `#[vela::object]`: lifetimes and constants are refused.
fn type_params(generics: &syn::Generics) -> syn::Result<Vec<syn::Ident>> {
    generics
        .params
        .iter()
        .map(|param| match param {
            syn::GenericParam::Type(param) => Ok(param.ident.clone()),
            other => Err(syn::Error::new_spanned(
                other,
                "#[vela::object] takes type parameters only: its values are copied, so it cannot borrow",
            )),
        })
        .collect()
}

/// `ty` with each type parameter in `params` replaced by its stand-in (`__Param_T`).
fn substitute(ty: &mut Type, params: &[syn::Ident]) {
    match ty {
        Type::Path(path) => {
            if path.qself.is_none()
                && let Some(ident) = path.path.get_ident()
                && params.contains(ident)
            {
                let stand_in = format_ident!("__Param_{}", ident);
                *ty = syn::parse_quote!(#stand_in);
                return;
            }
            if let Some(qself) = &mut path.qself {
                substitute(&mut qself.ty, params);
            }
            for segment in &mut path.path.segments {
                if let PathArguments::AngleBracketed(args) = &mut segment.arguments {
                    for arg in &mut args.args {
                        if let GenericArgument::Type(inner) = arg {
                            substitute(inner, params);
                        }
                    }
                }
            }
        }
        Type::Reference(reference) => substitute(&mut reference.elem, params),
        Type::Slice(slice) => substitute(&mut slice.elem, params),
        Type::Array(array) => substitute(&mut array.elem, params),
        Type::Paren(paren) => substitute(&mut paren.elem, params),
        Type::Group(group) => substitute(&mut group.elem, params),
        Type::Tuple(tuple) => tuple.elems.iter_mut().for_each(|elem| substitute(elem, params)),
        _ => {}
    }
}

/// `input` with its fields' types substituted (see [substitute]).
fn substituted(input: &DeriveInput, params: &[syn::Ident]) -> DeriveInput {
    let mut input = input.clone();
    let fields: Vec<&mut syn::Field> = match &mut input.data {
        Data::Struct(data) => data.fields.iter_mut().collect(),
        Data::Enum(data) => data.variants.iter_mut().flat_map(|variant| variant.fields.iter_mut()).collect(),
        Data::Union(_) => Vec::new(),
    };
    for field in fields {
        substitute(&mut field.ty, params);
    }
    input
}

fn expand(input: &DeriveInput, options: &Options, which: Which) -> syn::Result<Tokens> {
    let params = type_params(&input.generics)?;
    let name = &input.ident;
    let ts_name = options.rename.clone().unwrap_or_else(|| name.to_string());
    let v = krate();
    let (from, into, mut declaration) = conversions(input, options, which, &ts_name)?;
    // A generic type is declared once, generic (`interface Page<T>`), its fields' types
    // made with a stand-in per parameter whose TypeScript is the parameter's name; a use
    // names the arguments (`Page<number>`).
    let mut stand_ins = Vec::new();
    let ts_args = |trait_: Tokens| -> Tokens {
        if params.is_empty() {
            return quote!(::std::string::String::from(#ts_name));
        }
        quote! {
            ::std::format!("{}<{}>", #ts_name, [#(<#params as #trait_>::ts_type(d)),*].join(", "))
        }
    };
    let from_name = ts_args(quote!(#v::FromJs));
    let into_name = ts_args(quote!(#v::IntoJs));
    if !params.is_empty() {
        let generic_name = format!("{ts_name}<{}>", params.iter().map(ToString::to_string).collect::<Vec<_>>().join(", "));
        let (_, _, generic) = conversions(&substituted(input, &params), options, which, &generic_name)?;
        declaration = generic;
        for param in &params {
            let stand_in = format_ident!("__Param_{}", param);
            let text = param.to_string();
            stand_ins.push(quote! {
                #[allow(non_camel_case_types)]
                struct #stand_in;
                impl #v::FromJs for #stand_in {
                    fn from_js(_: &mut #v::Cx<'_>, _: #v::JsValue) -> ::std::result::Result<Self, #v::Throw> {
                        ::std::result::Result::Err(#v::Throw::type_error("a type parameter's stand-in"))
                    }
                    fn ts_type(_: &mut #v::Declarations) -> ::std::string::String {
                        ::std::string::String::from(#text)
                    }
                }
                impl #v::IntoJs for #stand_in {
                    fn into_js(self, _: &mut #v::Cx<'_>) -> ::std::result::Result<#v::JsValue, #v::Throw> {
                        ::std::result::Result::Err(#v::Throw::type_error("a type parameter's stand-in"))
                    }
                    fn ts_type(_: &mut #v::Declarations) -> ::std::string::String {
                        ::std::string::String::from(#text)
                    }
                }
            });
        }
    }
    let bounded = |trait_: Tokens| -> syn::Generics {
        let mut generics = input.generics.clone();
        let where_clause = generics.make_where_clause();
        for param in &params {
            where_clause.predicates.push(syn::parse_quote!(#param: #trait_));
        }
        generics
    };
    let from_generics = bounded(quote!(#v::FromJs));
    let into_generics = bounded(quote!(#v::IntoJs));
    let (from_impl_generics, ty_generics, from_where) = from_generics.split_for_impl();
    let (into_impl_generics, _, into_where) = into_generics.split_for_impl();
    let from_impl = (which != Which::Into).then(|| {
        quote! {
            impl #from_impl_generics #v::FromJs for #name #ty_generics #from_where {
                #[allow(unused_variables)]
                fn from_js(cx: &mut #v::Cx<'_>, value: #v::JsValue) -> ::std::result::Result<Self, #v::Throw> {
                    #from
                }
                fn ts_type(d: &mut #v::Declarations) -> ::std::string::String {
                    #declaration
                    #from_name
                }
            }
        }
    });
    let into_impl = (which != Which::From).then(|| {
        quote! {
            impl #into_impl_generics #v::IntoJs for #name #ty_generics #into_where {
                fn into_js(self, cx: &mut #v::Cx<'_>) -> ::std::result::Result<#v::JsValue, #v::Throw> {
                    #into
                }
                fn ts_type(d: &mut #v::Declarations) -> ::std::string::String {
                    #declaration
                    #into_name
                }
            }
        }
    });
    Ok(quote! {
        const _: () = {
            #(#stand_ins)*
            #from_impl
            #into_impl
        };
    })
}

/// The conversions of `input` and its declaration (as `ts_name`).
fn conversions(input: &DeriveInput, options: &Options, which: Which, ts_name: &str) -> syn::Result<(Tokens, Tokens, Tokens)> {
    let ts_name = ts_name.to_string();
    let doc = tsdoc(&input.attrs, "");
    let v = krate();
    Ok(match &input.data {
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
