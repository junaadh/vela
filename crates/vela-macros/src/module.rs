//! `#[vela::module]`: a Rust module as a TypeScript one. What it exports is found among its
//! items, so nothing is listed twice.
use super::*;
use syn::punctuated::Punctuated;
use syn::{Item, ItemImpl, ItemMod, Meta, Path, Token, Visibility, parse_quote};

/// Whether `attr` is Vela's `name` macro: `#[vela::name]`, or `#[name]` once imported.
fn is(attr: &Attribute, name: &str) -> bool {
    let path = attr.path();
    path.is_ident(name) || path.segments.len() == 2 && path.segments[0].ident == "vela" && path.segments[1].ident == name
}

fn marked(attrs: &[Attribute], name: &str) -> bool {
    attrs.iter().any(|attr| is(attr, name))
}

fn conditions(attrs: &[Attribute]) -> Vec<Attribute> {
    attrs.iter().filter(|attr| attr.path().is_ident("cfg")).cloned().collect()
}

/// The `#[vela(..)]` options of an item, which only this macro reads.
fn take_options(attrs: &mut Vec<Attribute>) -> syn::Result<Options> {
    let options = options(attrs)?;
    attrs.retain(|attr| !attr.path().is_ident("vela"));
    Ok(options)
}

/// The name of the type a block is for.
fn class_of(block: &ItemImpl) -> Option<syn::Ident> {
    match &*block.self_ty {
        Type::Path(path) if path.qself.is_none() => path.path.get_ident().cloned().or_else(|| {
            let last = path.path.segments.last()?;
            (path.path.segments.len() == 1).then(|| last.ident.clone())
        }),
        _ => None,
    }
}

/// Adds `traits` to the `traits(..)` of a `#[vela::class]` or `#[vela::methods]`.
fn collect(attr: &mut Attribute, traits: &[Path]) -> syn::Result<()> {
    if traits.is_empty() {
        return Ok(());
    }
    let mut arguments: Vec<Meta> = match &attr.meta {
        Meta::List(_) => attr.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)?.into_iter().collect(),
        _ => Vec::new(),
    };
    let mut all = traits.to_vec();
    if let Some(at) = arguments.iter().position(|meta| meta.path().is_ident("traits")) {
        let listed = arguments.remove(at).require_list()?.parse_args_with(Punctuated::<Path, Token![,]>::parse_terminated)?;
        all.extend(listed);
    }
    let path = attr.path().clone();
    *attr = parse_quote!(#[#path(#(#arguments,)* traits(#(#all),*))]);
    Ok(())
}

/// Joins the contracts implemented in the module with the block or struct that lists them.
fn join_contracts(items: &mut Vec<Item>) -> syn::Result<()> {
    let contracts: Vec<syn::Ident> = items
        .iter()
        .filter_map(|item| match item {
            Item::Trait(item) if marked(&item.attrs, "interface") || marked(&item.attrs, "abstract_class") => {
                Some(item.ident.clone())
            }
            _ => None,
        })
        .collect();
    let mut implemented: Vec<(syn::Ident, Path)> = Vec::new();
    for item in items.iter_mut() {
        let Item::Impl(block) = item else { continue };
        let Some((_, path, _)) = &block.trait_ else { continue };
        let path = path.clone();
        let bound = marked(&block.attrs, "methods");
        if !bound && !path.get_ident().is_some_and(|name| contracts.contains(name)) {
            continue;
        }
        let Some(class) = class_of(block) else { continue };
        if let Some(condition) = conditions(&block.attrs).first() {
            return Err(syn::Error::new_spanned(
                condition,
                "a contract implemented under #[cfg] cannot be collected: implement it for every configuration",
            ));
        }
        if !bound {
            block.attrs.push(parse_quote!(#[::vela::methods]));
        }
        implemented.push((class, path));
    }
    let mut added = Vec::new();
    for index in 0..items.len() {
        let Item::Struct(class) = &items[index] else { continue };
        if !marked(&class.attrs, "class") {
            continue;
        }
        let name = class.ident.clone();
        let generic = !class.generics.params.is_empty();
        let conditions = conditions(&class.attrs);
        let traits: Vec<Path> = implemented.iter().filter(|(class, _)| *class == name).map(|(_, path)| path.clone()).collect();
        let block = items.iter_mut().find_map(|item| match item {
            Item::Impl(block)
                if block.trait_.is_none() && marked(&block.attrs, "methods") && class_of(block).as_ref() == Some(&name) =>
            {
                block.attrs.iter_mut().find(|attr| is(attr, "methods"))
            }
            _ => None,
        });
        if let Some(attr) = block {
            collect(attr, &traits)?;
            continue;
        }
        let Item::Struct(class) = &mut items[index] else { continue };
        let Some(attr) = class.attrs.iter_mut().find(|attr| is(attr, "class")) else { continue };
        let lists = match &attr.meta {
            Meta::List(_) => attr
                .parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)?
                .iter()
                .any(|meta| meta.path().is_ident("traits")),
            _ => false,
        };
        if lists || !traits.is_empty() {
            collect(attr, &traits)?;
        } else if !generic {
            // Nothing but fields: the class still needs its (empty) list of methods.
            added.push(parse_quote!(#(#conditions)* #[::vela::methods] impl #name {}));
        }
    }
    items.extend(added);
    Ok(())
}

pub(super) fn expand(input: &mut ItemMod, name: Option<String>) -> syn::Result<Tokens> {
    let name = name.unwrap_or_else(|| input.ident.to_string().trim_start_matches("r#").to_owned());
    let Some((_, items)) = &mut input.content else {
        return Err(syn::Error::new_spanned(&input.ident, "#[vela::module] takes a module with its items in it: mod name { .. }"));
    };
    join_contracts(items)?;
    let mut steps = Vec::new();
    for item in items.iter_mut() {
        match item {
            Item::Fn(function) => {
                if function.sig.ident == "register" {
                    return Err(syn::Error::new_spanned(
                        &function.sig.ident,
                        "#[vela::module] makes the module's `register`: give this function another name, and \
                         #[vela(name = \"register\")] for JavaScript",
                    ));
                }
                let explicit = marked(&function.attrs, "function");
                if !explicit {
                    let options = take_options(&mut function.attrs)?;
                    if options.skip || matches!(function.vis, Visibility::Inherited) {
                        continue;
                    }
                    function.attrs.push(match options.rename {
                        Some(name) => parse_quote!(#[::vela::function(name = #name)]),
                        None => parse_quote!(#[::vela::function]),
                    });
                }
                let (ident, conditions) = (&function.sig.ident, conditions(&function.attrs));
                steps.push(quote!(#(#conditions)* { module.add(#ident::export())?; }));
            }
            Item::Const(constant) => {
                let options = take_options(&mut constant.attrs)?;
                if options.skip || matches!(constant.vis, Visibility::Inherited) || constant.ident == "_" {
                    continue;
                }
                let (ident, ty, conditions) = (&constant.ident, &constant.ty, conditions(&constant.attrs));
                let name = options.rename.unwrap_or_else(|| ident.to_string().trim_start_matches("r#").to_owned());
                let doc = classes::docs(&constant.attrs);
                steps.push(quote!(#(#conditions)* {
                    #[allow(deprecated)]
                    module.constant(::vela::Export::new(#name, || -> #ty { #ident }).doc(#doc))?;
                }));
            }
            // A generic class is exported by the aliases that name its instances.
            Item::Struct(class) if marked(&class.attrs, "class") && class.generics.params.is_empty() => {
                let (ident, conditions) = (&class.ident, conditions(&class.attrs));
                steps.push(quote!(#(#conditions)* { module.class::<#ident>()?; }));
            }
            Item::Type(alias) if marked(&alias.attrs, "class") => {
                let mut name = alias.ident.to_string();
                for attr in alias.attrs.iter().filter(|attr| is(attr, "class") && matches!(attr.meta, Meta::List(_))) {
                    let mut options = Options::default();
                    attr.parse_nested_meta(|meta| options.parse(meta))?;
                    name = options.rename.unwrap_or(name);
                }
                alias.attrs.retain(|attr| !is(attr, "class"));
                let (ident, conditions) = (&alias.ident, conditions(&alias.attrs));
                steps.push(quote!(#(#conditions)* { module.class_as::<#ident>(#name)?; }));
            }
            _ => {}
        }
    }
    let doc = format!("Registers what this module exports as the JavaScript module `{name}`.");
    items.push(parse_quote! {
        #[doc = #doc]
        pub fn register(rt: &mut ::vela::Rt) -> ::core::result::Result<::vela::Module<'_>, ::vela::RegistrationError> {
            #[allow(unused_mut)]
            let mut module = rt.module(#name);
            #(#steps)*
            ::core::result::Result::Ok(module)
        }
    });
    Ok(quote!(#input))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_a_module_cannot_hold() {
        for (mut input, expected) in [
            (parse_quote!(mod app;), "items in it"),
            (parse_quote!(mod app { pub fn register() {} }), "another name"),
            (
                parse_quote!(mod app {
                    #[vela::interface] trait Named {}
                    #[cfg(unix)] impl Named for Dog {}
                }),
                "#[cfg]",
            ),
        ] {
            let error = expand(&mut input, None).unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
        }
    }
}
