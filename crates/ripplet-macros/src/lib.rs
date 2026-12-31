//! Derive macros for [Ripplet](https://docs.rs/ripplet). Use them through
//! `ripplet`: `use ripplet::prelude::*; #[derive(FieldStore)]`.

#![warn(missing_docs)]
use proc_macro::TokenStream;
use proc_macro2::Span;
use quote::{format_ident, quote};
use syn::{Data, DeriveInput, Error, Field, Fields, Generics, parse_macro_input, parse_quote};

/// Generates a field-level store: `#[derive(FieldStore)] struct Doc { .. }` makes
/// `DocStore`, a `Copy` struct with one signal per field, so readers of one
/// field don't re-render when another changes. See `ripplet::FieldStore`.
///
/// Mark a field `#[store(nested)]` when its type also derives `FieldStore`: it
/// becomes that type's store instead of a single signal.
///
/// The struct may be generic: a field of type `T` needs what any field needs
/// (`T: Clone + PartialEq + 'static`), which the generated code asks for.
#[proc_macro_derive(FieldStore, attributes(store))]
pub fn derive_field_store(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand(input).unwrap_or_else(Error::into_compile_error).into()
}

/// Renamed to [`FieldStore`](macro@FieldStore).
#[deprecated(since = "3.0.0", note = "renamed to `#[derive(FieldStore)]`, as `store()` is something else")]
#[proc_macro_derive(Store, attributes(store))]
pub fn derive_store(input: TokenStream) -> TokenStream {
    derive_field_store(input)
}

/// Generates `ripplet::inspector::Inspect` for a struct's field store
/// (derive `FieldStore` too), so `inspector(id, store)` shows each field with an
/// editor. Field options: `#[inspect(label = "..", min = 0.0, max = 1.0,
/// step = 0.1, suffix = "px", section = "..", skip)]`. A `#[store(nested)]`
/// field becomes a section of its own fields.
#[proc_macro_derive(Inspect, attributes(inspect))]
pub fn derive_inspect(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand_inspect(input).unwrap_or_else(Error::into_compile_error).into()
}

fn is_nested(field: &Field) -> bool {
    field.attrs.iter().filter(|a| a.path().is_ident("store")).any(|a| {
        let mut nested = false;
        let _ = a.parse_nested_meta(|m| {
            nested |= m.path.is_ident("nested");
            Ok(())
        });
        nested
    })
}

/// `generics`, and what the store of a generic struct needs besides: with
/// only the struct's own bounds, the generated code wouldn't compile, and
/// the errors would be about code nobody can see.
fn store_generics<'a>(
    generics: &Generics,
    fields: impl IntoIterator<Item = &'a Field>,
    inspect: bool,
) -> Generics {
    fn mentions(tokens: proc_macro2::TokenStream, params: &[syn::Ident]) -> bool {
        tokens.into_iter().any(|t| match t {
            proc_macro2::TokenTree::Ident(i) => params.contains(&i),
            proc_macro2::TokenTree::Group(g) => mentions(g.stream(), params),
            _ => false,
        })
    }
    let params: Vec<_> = generics.type_params().map(|p| p.ident.clone()).collect();
    let mut generics = generics.clone();
    if params.is_empty() {
        return generics;
    }
    let bounds = generics.make_where_clause();
    for param in &params {
        bounds.predicates.push(parse_quote! { #param: 'static });
    }
    for field in fields {
        let ty = &field.ty;
        if !mentions(quote! { #ty }, &params) {
            continue;
        }
        let nested = is_nested(field);
        bounds.predicates.push(match nested {
            true => parse_quote! { #ty: ::ripplet::FieldStore },
            false => parse_quote! { #ty: ::core::clone::Clone + ::core::cmp::PartialEq + 'static },
        });
        if inspect && !is_skipped(field) {
            bounds.predicates.push(match nested {
                true => parse_quote! { <#ty as ::ripplet::FieldStore>::Store: ::ripplet::inspector::Inspect },
                false => parse_quote! { #ty: ::ripplet::inspector::Editable },
            });
        }
    }
    generics
}

fn is_skipped(field: &Field) -> bool {
    field.attrs.iter().filter(|a| a.path().is_ident("inspect")).any(|a| {
        let mut skip = false;
        // The other options have values: read past them.
        let _ = a.parse_nested_meta(|m| {
            skip |= m.path.is_ident("skip");
            if m.input.peek(syn::Token![=]) {
                m.value()?.parse::<syn::Expr>()?;
            }
            Ok(())
        });
        skip
    })
}

fn expand_inspect(input: DeriveInput) -> syn::Result<proc_macro2::TokenStream> {
    let name = &input.ident;
    let store = format_ident!("{}Store", name);
    let fields = match &input.data {
        Data::Struct(s) => match &s.fields {
            Fields::Named(f) => &f.named,
            _ => {
                return Err(Error::new(
                    Span::call_site(),
                    "#[derive(Inspect)] needs a struct with named fields",
                ));
            }
        },
        _ => return Err(Error::new(Span::call_site(), "#[derive(Inspect)] only works on structs")),
    };
    let generics = store_generics(&input.generics, fields, true);
    let (impl_g, ty_g, where_c) = generics.split_for_impl();
    let mut rows = Vec::new();
    for f in fields {
        let fname = f.ident.as_ref().expect("named");
        let fty = &f.ty;
        let nested = is_nested(f);
        let mut label: Option<String> = None;
        let mut section: Option<String> = None;
        let mut skip = false;
        let mut opts = Vec::new();
        for attr in f.attrs.iter().filter(|a| a.path().is_ident("inspect")) {
            attr.parse_nested_meta(|meta| {
                let key = meta.path.get_ident().map(|i| i.to_string()).unwrap_or_default();
                match key.as_str() {
                    "skip" => skip = true,
                    "label" => label = Some(meta.value()?.parse::<syn::LitStr>()?.value()),
                    "section" => section = Some(meta.value()?.parse::<syn::LitStr>()?.value()),
                    "suffix" => {
                        let v = meta.value()?.parse::<syn::LitStr>()?.value();
                        opts.push(quote! { .suffix(#v) });
                    }
                    "min" | "max" | "step" => {
                        let e: syn::Expr = meta.value()?.parse()?;
                        let method = format_ident!("{}", key);
                        opts.push(quote! { .#method((#e) as f64) });
                    }
                    _ => {
                        return Err(meta.error(
                            "unknown inspect option; expected label, min, max, step, suffix, section or skip",
                        ));
                    }
                }
                Ok(())
            })?;
        }
        if skip {
            continue;
        }
        if nested && !opts.is_empty() {
            return Err(Error::new_spanned(
                fname,
                "min, max, step and suffix do nothing on a nested field: put them on the fields inside it",
            ));
        }
        let field_id = fname.to_string();
        let label_expr = match &label {
            Some(l) => quote! { #l.to_string() },
            None => quote! { ::ripplet::inspector::humanize(#field_id) },
        };
        let with_section = match &section {
            Some(s) => quote! { .section(#s) },
            None => quote! {},
        };
        if nested {
            rows.push(quote! {
                let label = #label_expr;
                out.extend(
                    ::ripplet::inspector::Inspect::properties(&self.#fname, &format!("{id}-{}", #field_id))
                        .into_iter()
                        .map(|p| p.or_section(label.clone()) #with_section),
                );
            });
        } else {
            rows.push(quote! {
                out.push(
                    ::ripplet::inspector::property::<#fty>(
                        #label_expr,
                        format!("{id}-{}", #field_id),
                        self.#fname,
                        ::ripplet::inspector::EditorOptions::default() #(#opts)*,
                    ) #with_section,
                );
            });
        }
    }
    Ok(quote! {
        impl #impl_g ::ripplet::inspector::Inspect for #store #ty_g #where_c {
            fn properties(&self, id: &str) -> ::std::vec::Vec<::ripplet::inspector::Property> {
                let mut out = ::std::vec::Vec::new();
                #(#rows)*
                out
            }
        }
    })
}

fn expand(input: DeriveInput) -> syn::Result<proc_macro2::TokenStream> {
    let name = &input.ident;
    let vis = &input.vis;
    let store = format_ident!("{}Store", name);
    let fields = match &input.data {
        Data::Struct(s) => match &s.fields {
            Fields::Named(f) => &f.named,
            _ => {
                return Err(Error::new(
                    Span::call_site(),
                    "#[derive(FieldStore)] needs a struct with named fields",
                ));
            }
        },
        _ => return Err(Error::new(Span::call_site(), "#[derive(FieldStore)] only works on structs")),
    };
    let generics = store_generics(&input.generics, fields, false);
    let (impl_g, ty_g, where_c) = generics.split_for_impl();

    let mut decls = Vec::new();
    let mut news = Vec::new();
    let mut gets = Vec::new();
    let mut gets_untracked = Vec::new();
    let mut sets = Vec::new();
    let mut tracks = Vec::new();
    let mut names = Vec::new();
    for f in fields {
        let fname = f.ident.as_ref().expect("named");
        let fvis = &f.vis;
        let fty = &f.ty;
        let mut nested = false;
        for attr in f.attrs.iter().filter(|a| a.path().is_ident("store")) {
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("nested") {
                    nested = true;
                    Ok(())
                } else {
                    Err(meta.error("unknown store option; expected `nested`"))
                }
            })?;
        }
        let doc = format!("The `{fname}` field.");
        names.push(fname.clone());
        if nested {
            decls.push(quote! { #[doc = #doc] #fvis #fname: <#fty as ::ripplet::FieldStore>::Store });
            news.push(quote! { #fname: <#fty as ::ripplet::FieldStore>::into_store(#fname) });
            gets.push(quote! { #fname: ::ripplet::FieldStoreOps::get(&self.#fname) });
            gets_untracked.push(quote! { #fname: ::ripplet::FieldStoreOps::get_untracked(&self.#fname) });
            sets.push(quote! { ::ripplet::FieldStoreOps::set(&self.#fname, #fname); });
            tracks.push(quote! { ::ripplet::FieldStoreOps::track(&self.#fname, history); });
        } else {
            decls.push(quote! { #[doc = #doc] #fvis #fname: ::ripplet::reactive::Signal<#fty> });
            news.push(quote! { #fname: ::ripplet::reactive::signal(#fname) });
            gets.push(quote! { #fname: self.#fname.get() });
            gets_untracked.push(quote! { #fname: self.#fname.get_untracked() });
            // `set` skips a field whose value is unchanged.
            sets.push(quote! { self.#fname.set(#fname); });
            tracks.push(quote! { history.track(self.#fname); });
        }
    }
    let store_doc = format!("Field-level store for [`{name}`]: one signal per field. `Copy`.");

    Ok(quote! {
        #[doc = #store_doc]
        #vis struct #store #impl_g #where_c {
            #(#decls,)*
        }

        impl #impl_g ::core::clone::Clone for #store #ty_g #where_c {
            fn clone(&self) -> Self { *self }
        }
        impl #impl_g ::core::marker::Copy for #store #ty_g #where_c {}

        impl #impl_g ::ripplet::FieldStoreOps for #store #ty_g #where_c {
            type Value = #name #ty_g;

            fn get(&self) -> #name #ty_g {
                #name { #(#gets,)* }
            }

            fn get_untracked(&self) -> #name #ty_g {
                #name { #(#gets_untracked,)* }
            }

            fn set(&self, value: #name #ty_g) {
                let #name { #(#names,)* } = value;
                ::ripplet::reactive::batch(|| { #(#sets)* });
            }

            fn track(&self, history: &::ripplet::UndoHistory) {
                #(#tracks)*
            }
        }

        impl #impl_g ::ripplet::FieldStore for #name #ty_g #where_c {
            type Store = #store #ty_g;

            fn into_store(self) -> #store #ty_g {
                let #name { #(#names,)* } = self;
                #store { #(#news,)* }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    type Expand = fn(DeriveInput) -> syn::Result<proc_macro2::TokenStream>;

    fn error(expand: Expand, code: &str) -> String {
        expand(syn::parse_str(code).unwrap()).expect_err(code).to_string()
    }

    /// What works is tested by use, in `ripplet`'s tests; this is what a
    /// mistake says.
    #[test]
    fn unsupported_types_say_so() {
        for expand in [expand as Expand, expand_inspect] {
            for code in ["struct A(u8);", "struct A;"] {
                assert!(error(expand, code).contains("named fields"), "{code}");
            }
            for code in ["enum A { B }", "union A { b: u8 }"] {
                assert!(error(expand, code).contains("only works on structs"), "{code}");
            }
        }
    }

    #[test]
    fn options_that_would_do_nothing_say_so() {
        let code = "struct A { #[store(nested)] #[inspect(max = 10.0)] brush: Brush }";
        assert!(error(expand_inspect, code).contains("nested field"));
    }

    #[test]
    fn structs_expand() {
        for expand in [expand as Expand, expand_inspect] {
            let input = syn::parse_str("pub struct Doc { pub title: String, count: u32 }").unwrap();
            assert!(!expand(input).unwrap().is_empty());
        }
    }
}
