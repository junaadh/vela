//! Class fields and inherent methods generate concrete bindings. Trait methods
//! are lowered from their declaration so defaults, names and docs survive impls
//! in other modules. One collector joins them without global macro state.
use super::*;
use syn::{ImplItem, ItemImpl, ItemTrait, Path, TraitItem, Visibility, parse_quote};

#[derive(Default)]
struct MemberOptions {
    constructor: bool,
    getter: bool,
    setter: bool,
    skip: bool,
    name: Option<String>,
    private: bool,
    protected: bool,
    readonly: bool,
    optional: bool,
    rest: bool,
}

pub(super) fn docs(attrs: &[Attribute]) -> String {
    let mut doc = tsdoc_text(attrs);
    for attr in attrs.iter().filter(|a| a.path().is_ident("deprecated")) {
        let mut note = String::new();
        if let syn::Meta::NameValue(pair) = &attr.meta {
            if let syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(value),
                ..
            }) = &pair.value
            {
                note = value.value();
            }
        } else if let Ok(items) =
            attr.parse_args_with(syn::punctuated::Punctuated::<syn::MetaNameValue, syn::Token![,]>::parse_terminated)
        {
            for pair in items {
                if pair.path.is_ident("note") {
                    if let syn::Expr::Lit(syn::ExprLit {
                        lit: syn::Lit::Str(value),
                        ..
                    }) = pair.value
                    {
                        note = value.value();
                    }
                }
            }
        }
        if !doc.is_empty() {
            doc.push('\n');
        }
        doc.push_str(&format!("@deprecated {note}"));
    }
    doc
}

fn options(attrs: &mut Vec<Attribute>, vis: Option<&Visibility>) -> syn::Result<MemberOptions> {
    let mut o = MemberOptions::default();
    for attr in attrs.iter() {
        if attr.path().is_ident("ro") {
            attr.meta.require_path_only()?;
            o.readonly = true;
        }
        if attr.path().is_ident("vela") {
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("constructor") {
                    o.constructor = true;
                } else if meta.path.is_ident("getter") {
                    o.getter = true;
                } else if meta.path.is_ident("setter") {
                    o.setter = true;
                } else if meta.path.is_ident("skip") {
                    o.skip = true;
                } else if meta.path.is_ident("protected") {
                    o.protected = true;
                } else if meta.path.is_ident("ro") {
                    o.readonly = true;
                } else if meta.path.is_ident("name") || meta.path.is_ident("rename") {
                    o.name = Some(meta.value()?.parse::<LitStr>()?.value());
                } else {
                    return Err(meta.error("unknown Vela class member option"));
                }
                Ok(())
            })?;
        }
    }
    if o.name.as_ref().is_some_and(|name| name.starts_with('#')) {
        return Err(syn::Error::new_spanned(
            &attrs[0],
            "use Rust visibility instead of a # prefix in the name",
        ));
    }
    if (o.constructor as u8 + o.getter as u8 + o.setter as u8) > 1 {
        return Err(syn::Error::new_spanned(
            &attrs[0],
            "constructor, getter and setter are mutually exclusive",
        ));
    }
    attrs.retain(|a| !a.path().is_ident("vela") && !a.path().is_ident("ro"));
    o.private = matches!(vis, Some(Visibility::Inherited)) && !o.protected;
    Ok(o)
}

impl MemberOptions {
    fn parameters(&mut self, sig: &mut syn::Signature) -> syn::Result<()> {
        if self.readonly {
            return Err(syn::Error::new_spanned(sig, "#[ro] applies to fields only"));
        }
        if self.constructor && self.private {
            return Err(syn::Error::new_spanned(
                sig,
                "a constructor must have explicit visibility",
            ));
        }
        let len = sig.inputs.len();
        for (i, arg) in sig.inputs.iter_mut().enumerate() {
            let syn::FnArg::Typed(param) = arg else { continue };
            for a in param.attrs.iter().filter(|a| a.path().is_ident("vela")) {
                a.parse_nested_meta(|meta| {
                    if i + 1 != len || self.getter || self.setter || self.optional || self.rest {
                        return Err(meta.error("only the final ordinary parameter can be optional or rest"));
                    }
                    let ty = last_segment(&param.ty);
                    if meta.path.is_ident("optional") && ty.as_deref() == Some("Option") {
                        self.optional = true;
                    } else if meta.path.is_ident("rest") && ty.as_deref() == Some("Vec") {
                        self.rest = true;
                    } else {
                        return Err(meta.error("expected optional on Option<T> or rest on Vec<T>"));
                    }
                    Ok(())
                })?;
            }
            param.attrs.retain(|a| !a.path().is_ident("vela"));
        }
        Ok(())
    }
}

/// Whether the last parameter of a function is `#[vela(optional)]` or `#[vela(rest)]`.
pub(super) fn last_parameter(sig: &mut syn::Signature) -> syn::Result<(bool, bool)> {
    let mut options = MemberOptions::default();
    options.parameters(sig)?;
    Ok((options.optional, options.rest))
}

pub(super) fn fields(input: &mut DeriveInput, generics: &mut syn::Generics) -> syn::Result<Vec<Tokens>> {
    let mut out = vec![];
    let Data::Struct(data) = &mut input.data else {
        return Err(syn::Error::new_spanned(input, "a class must be a struct"));
    };
    for field in &mut data.fields {
        let o = options(&mut field.attrs, Some(&field.vis))?;
        if o.skip {
            continue;
        }
        let Some(id) = &field.ident else { continue };
        if o.getter || o.setter || o.constructor {
            return Err(syn::Error::new_spanned(
                field,
                "use getter, setter and constructor on methods",
            ));
        }
        let mut name = o.name.unwrap_or_else(|| camel(&id.to_string()));
        if o.private {
            name.insert(0, '#');
        }
        let ty = &field.ty;
        if !generics.params.is_empty() {
            let predicates = &mut generics.make_where_clause().predicates;
            predicates.push(parse_quote!(#ty: ::core::clone::Clone + ::vela::IntoJs));
            if !o.readonly {
                predicates.push(parse_quote!(#ty: ::vela::FromJs));
            }
        }
        let doc = docs(&field.attrs);
        let protected = o.protected;
        out.push(quote!{
            ::vela::Member::new(::vela::MemberKind::Field,#name,
                ::vela::Export::new(#name,|cx:&mut ::vela::Cx<'_>,this: ::vela::JsValue|->::core::result::Result<#ty,::vela::Throw>{
                    let held=::vela::__class::take::<Self>(cx,this)?;
                    let value=::core::clone::Clone::clone(&held.#id);
                    ::vela::__class::put(cx,this,held);
                    Ok(value)
                }).params(&["this"]).doc(#doc)).modifiers(#protected,false,false)
        });
        if !o.readonly {
            out.push(quote!{
                ::vela::Member::new(::vela::MemberKind::FieldSetter,#name,
                    ::vela::Export::new(#name,|cx:&mut ::vela::Cx<'_>,this: ::vela::JsValue,value:#ty|->::core::result::Result<(),::vela::Throw>{
                        let mut held=::vela::__class::take::<Self>(cx,this)?;
                        held.#id=value;
                        ::vela::__class::put(cx,this,held);
                        Ok(())
                    }).params(&["this","value"])).modifiers(#protected,false,false)
            });
        }
    }
    Ok(out)
}

pub(super) fn methods(args: TokenStream, item: TokenStream) -> TokenStream {
    let mut block = parse_macro_input!(item as ItemImpl);
    let mut traits = Vec::<Path>::new();
    let parser = syn::meta::parser(|meta| {
        if !meta.path.is_ident("traits") {
            return Err(meta.error("expected traits(...)"));
        }
        meta.parse_nested_meta(|t| {
            traits.push(t.path);
            Ok(())
        })
    });
    parse_macro_input!(args with parser);
    expand_methods(&mut block, &traits)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

fn expand_methods(block: &mut ItemImpl, traits: &[Path]) -> syn::Result<Tokens> {
    if block.trait_.is_some() {
        if !traits.is_empty() {
            return Err(syn::Error::new_spanned(block, "collect traits on the inherent impl"));
        }
        let names = block
            .items
            .iter()
            .filter_map(|item| match item {
                ImplItem::Fn(f) => Some(f.sig.ident.to_string()),
                _ => None,
            })
            .collect::<Vec<_>>();
        block.items.push(parse_quote! {
            fn __vela_overrides()-> &'static [&'static str] where Self:Sized { &[#(#names),*] }
        });
        return Ok(quote!(#block));
    }
    let generics = static_generics(&block.generics, "a class")?;
    let mut members = vec![];
    for item in &mut block.items {
        match item {
            ImplItem::Fn(f) => {
                let mut o = options(&mut f.attrs, Some(&f.vis))?;
                if o.skip {
                    continue;
                }
                o.parameters(&mut f.sig)?;
                let id = &f.sig.ident;
                members.push(member(&f.sig, &f.attrs, &o, quote!(Self::#id))?);
            }
            ImplItem::Const(c) => {
                let o = options(&mut c.attrs, Some(&c.vis))?;
                if o.skip {
                    continue;
                }
                if o.getter || o.setter || o.constructor {
                    return Err(syn::Error::new_spanned(c, "expected a method"));
                }
                let id = &c.ident;
                let ty = &c.ty;
                let mut name = o
                    .name
                    .unwrap_or_else(|| id.to_string().trim_start_matches("r#").to_owned());
                if o.private {
                    name.insert(0, '#');
                }
                let doc = docs(&c.attrs);
                let protected = o.protected;
                members.push(quote!(::vela::Member::new(::vela::MemberKind::Constant,#name,
                    ::vela::Export::new(#name,||->#ty{Self::#id}).doc(#doc)).modifiers(#protected,false,false)));
            }
            _ => (),
        }
    }
    let self_ty = &block.self_ty;
    let (imp, _, wh) = generics.split_for_impl();
    Ok(quote! {
        #block
        #[allow(deprecated)]
        impl #imp ::vela::Methods for #self_ty #wh {
            fn members()->::std::vec::Vec<::vela::Member>{::std::vec![#(#members),*]}
            fn contracts()->::std::vec::Vec<::vela::__class::Contract>{
                ::std::vec![#(<Self as #traits>::__vela_contract()),*]
            }
        }
    })
}

pub(super) fn contract(args: TokenStream, item: TokenStream, abstract_class: bool) -> TokenStream {
    let mut input = parse_macro_input!(item as ItemTrait);
    let mut opts = Options::default();
    let parser = syn::meta::parser(|m| opts.parse(m));
    parse_macro_input!(args with parser);
    expand_contract(&mut input, abstract_class, opts)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

// Use the Rust signature to identify associated types. Matching on the
// rendered TS type would also replace unrelated occurrences of e.g. string.
fn symbolic(ty: &Type, assoc: &[syn::Ident], input: bool, used: &mut Vec<(syn::Ident, bool)>) -> Option<String> {
    let Type::Path(t) = ty else { return None };
    let last = t.path.segments.last()?;
    if t.path.segments.len() == 2 && t.path.segments[0].ident == "Self" && assoc.contains(&last.ident) {
        if !used
            .iter()
            .any(|(id, direction)| *id == last.ident && *direction == input)
        {
            used.push((last.ident.clone(), input));
        }
        return Some(last.ident.to_string());
    }
    let PathArguments::AngleBracketed(args) = &last.arguments else {
        return None;
    };
    let GenericArgument::Type(inner) = args.args.first()? else {
        return None;
    };
    if !matches!(last.ident.to_string().as_str(), "Option" | "Vec" | "Result") {
        return None;
    }
    let inner = symbolic(inner, assoc, input, used)?;
    match last.ident.to_string().as_str() {
        "Option" if input => Some(format!("{inner} | undefined | null")),
        "Option" => Some(format!("{inner} | undefined")),
        "Vec" => Some(format!("Array<{inner}>")),
        "Result" if !input => Some(inner),
        _ => None,
    }
}

fn expand_contract(input: &mut ItemTrait, base: bool, opts: Options) -> syn::Result<Tokens> {
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            "use an associated type for a generic host contract",
        ));
    }
    let id = &input.ident;
    let name = opts.rename.unwrap_or_else(|| id.to_string());
    let doc = docs(&input.attrs);
    let mut methods = vec![];
    let mut defaults = vec![];
    let mut needs_clone = false;
    let mut bounds = vec![];
    let assoc = input
        .items
        .iter()
        .filter_map(|i| match i {
            TraitItem::Type(t) => Some(t.ident.clone()),
            _ => None,
        })
        .collect::<Vec<_>>();
    let mut used = vec![];
    for item in &mut input.items {
        let TraitItem::Fn(f) = item else { continue };
        let mut o = options(&mut f.attrs, None)?;
        if o.skip {
            if f.default.is_none() {
                return Err(syn::Error::new_spanned(
                    &f.sig,
                    "a required contract method cannot be skipped",
                ));
            }
            continue;
        }
        if o.constructor || f.sig.receiver().is_none() || (!base && o.protected) {
            return Err(syn::Error::new_spanned(
                &f.sig,
                "contracts require instance methods, interfaces require public visibility",
            ));
        }
        o.parameters(&mut f.sig)?;
        needs_clone |= f.sig.asyncness.is_some();
        let method = &f.sig.ident;
        let wrapper = member(&f.sig, &f.attrs, &o, quote!(<Self as #id>::#method))?;
        let mut positions = vec![];
        for (index, ty) in f
            .sig
            .inputs
            .iter()
            .filter_map(|arg| match arg {
                syn::FnArg::Typed(p) if !is_cx(&p.ty) && !is_resolver(&p.ty) => Some(&p.ty),
                _ => None,
            })
            .enumerate()
        {
            if let Some(name) = symbolic(ty, &assoc, true, &mut used) {
                positions.push(quote!((#index,#name)));
            }
        }
        if let syn::ReturnType::Type(_, ty) = &f.sig.output {
            if let Some(name) = symbolic(ty, &assoc, false, &mut used) {
                positions.push(quote!((usize::MAX,#name)));
            }
        }
        let default = if base && f.default.is_some() {
            // A distinct call target keeps super.method() independent of the override.
            let mut copy = f.clone();
            let original = format_ident!("__vela_default_{}", method);
            copy.sig.ident = original.clone();
            copy.attrs = vec![parse_quote!(#[doc(hidden)])];
            defaults.push(copy);
            let original_wrapper = member(&f.sig, &f.attrs, &o, quote!(<Self as #id>::#original))?;
            quote!(Some(#original_wrapper))
        } else {
            quote!(None)
        };
        methods.push(quote!(::vela::__class::ContractMethod {
            implementation:#wrapper,
            default:#default,
            overridden:<Self as #id>::__vela_overrides().contains(&stringify!(#method)),
            symbolic:&[#(#positions),*],
        }));
    }
    let mut seen = std::collections::BTreeSet::new();
    let arguments = used
        .iter()
        .filter_map(|(ty, input)| {
            let conversion = if *input {
                quote!(::vela::FromJs)
            } else {
                quote!(::vela::IntoJs)
            };
            bounds.push(quote!(Self::#ty: #conversion + 'static));
            seen.insert(ty)
                .then(|| quote!((stringify!(#ty), <Self::#ty as #conversion>::ts_type)))
        })
        .collect::<Vec<_>>();
    if needs_clone {
        bounds.push(quote!(Self:Clone));
    }
    let parents = input
        .supertraits
        .iter()
        .filter_map(|b| {
            let syn::TypeParamBound::Trait(t) = b else { return None };
            let path = &t.path;
            if matches!(
                path.segments.last()?.ident.to_string().as_str(),
                "Send" | "Sync" | "Clone" | "Sized" | "Debug" | "Default" | "Any"
            ) {
                return None;
            }
            Some(path.clone())
        })
        .collect::<Vec<_>>();
    input.items.extend(defaults.into_iter().map(TraitItem::Fn));
    input.items.push(parse_quote! {
        #[doc(hidden)]
        fn __vela_overrides()-> &'static [&'static str] where Self:Sized { &[] }
    });
    input.items.push(parse_quote! {
        #[doc(hidden)]
        #[allow(deprecated)]
        fn __vela_contract()->::vela::__class::Contract where Self: ::vela::HostClass, #(#bounds,)* {
            ::vela::__class::Contract{
                id:concat!(module_path!(),"::",stringify!(#id)),name:#name,doc:#doc,base:#base,
                arguments:vec![#(#arguments),*],
                parents:vec![#(<Self as #parents>::__vela_contract()),*],
                methods:vec![#(#methods),*],
            }
        }
    });
    Ok(quote!(#input))
}
fn member(sig: &syn::Signature, attrs: &[Attribute], options: &MemberOptions, target: Tokens) -> syn::Result<Tokens> {
    if !sig.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &sig.generics,
            "a bound method needs a concrete signature",
        ));
    }
    let ident = &sig.ident;
    if sig.unsafety.is_some() || sig.variadic.is_some() {
        return Err(syn::Error::new_spanned(
            sig,
            "a host method must be safe and non-variadic",
        ));
    }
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
            return Err(syn::Error::new_spanned(
                sig,
                "a getter or setter takes &self or &mut self",
            ));
        }
        (.., Some(_)) => quote!(Method),
        (.., None) => quote!(Static),
    };
    if future {
        if options.constructor || options.getter || options.setter {
            return Err(syn::Error::new_spanned(
                sig,
                "a constructor, getter or setter cannot be async",
            ));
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
    let doc = docs(attrs);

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
            Some(_) => quote!(#target(&__this, #(#args),*)),
            None => quote!(#target(#(#args),*)),
        };
        let self_ty: Type = syn::parse_quote!(Self);
        let body = future_body(&lowered, receiver.map(|_| &self_ty), call);
        quote!(::vela::Export::new_async(#js_name, |cx: &mut ::vela::Cx<'_>, #this #(#params),*| { #body }))
    } else {
        let call = match receiver {
            Some(true) => quote!(#target(&mut *__held_this, #(#args),*)),
            Some(false) => quote!(#target(&*__held_this, #(#args),*)),
            None => quote!(#target(#(#args),*)),
        };
        let first: Vec<(Tokens, syn::Ident, Type)> = receiver
            .map(|_| (quote!(this), format_ident!("__held_this"), syn::parse_quote!(Self)))
            .into_iter()
            .collect();
        if options.constructor {
            let body = sync_body(
                &lowered,
                &first,
                call,
                quote!(::vela::__class::construct::<Self, _>(cx, this, __result)),
            );
            quote!(::vela::Export::new(#js_name, |cx: &mut ::vela::Cx<'_>, #this #(#params),*| -> ::core::result::Result<(), ::vela::Throw> { #body }))
        } else if let Some((resolver, ty)) = &lowered.resolver {
            let body = sync_body(&lowered, &first, call, quote!(::core::result::Result::Ok(())));
            quote!(::vela::Export::new_async(#js_name, |cx: &mut ::vela::Cx<'_>, #this #(#params,)* #resolver: #ty| -> ::core::result::Result<(), ::vela::Throw> { #body }))
        } else {
            let body = sync_body(&lowered, &first, call, quote!(::core::result::Result::Ok(__result)));
            quote!(::vela::Export::new(#js_name, |cx: &mut ::vela::Cx<'_>, #this #(#params),*| -> ::core::result::Result<#result, ::vela::Throw> { #body }))
        }
    };
    let protected = options.protected;
    let optional = options.optional;
    let rest = options.rest;
    let js_name = if options.private {
        format!("#{js_name}")
    } else {
        js_name
    };
    let callbacks = super::callbacks_of(sig);
    Ok(quote! {
        ::vela::Member::new(
            ::vela::MemberKind::#kind,
            #js_name,
            #export.params(&[#(#names),*]).doc(#doc)#callbacks,
        ).modifiers(#protected, #optional, #rest)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_method_modifiers() {
        for (mut block, expected) in [
            (parse_quote!(impl T { #[ro] pub fn f(&self){} }), "fields only"),
            (
                parse_quote!(impl T { #[vela(constructor)] fn new()->Self {T} }),
                "explicit visibility",
            ),
            (
                parse_quote!(impl T { #[vela(getter,setter)] pub fn f(&self){} }),
                "mutually exclusive",
            ),
            (
                parse_quote!(impl T { pub fn f(#[vela(rest)] a: Vec<u32>, b: u32){} }),
                "final ordinary parameter",
            ),
            (
                parse_quote!(impl T { pub fn f(#[vela(optional)] a: u32){} }),
                "Option<T>",
            ),
        ] {
            let err = expand_methods(&mut block, &[]).unwrap_err();
            assert!(err.to_string().contains(expected), "{err}");
        }
    }
}
