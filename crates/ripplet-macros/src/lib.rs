//! Derive macros for [Ripplet](https://docs.rs/ripplet). Use them through
//! `ripplet`: `use ripplet::prelude::*; #[derive(Store)]`.

use proc_macro::TokenStream;
use proc_macro2::Span;
use quote::{format_ident, quote};
use syn::{Data, DeriveInput, Error, Fields, parse_macro_input};

/// Generates a field-level store: `#[derive(Store)] struct Doc { .. }` makes
/// `DocStore`, a `Copy` struct with one signal per field, so readers of one
/// field don't re-render when another changes. See `ripplet::FieldStore`.
///
/// Mark a field `#[store(nested)]` when its type also derives `Store`: it
/// becomes that type's store instead of a single signal.
#[proc_macro_derive(Store, attributes(store))]
pub fn derive_store(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand(input).unwrap_or_else(Error::into_compile_error).into()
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
                    "#[derive(Store)] needs a struct with named fields",
                ));
            }
        },
        _ => return Err(Error::new(Span::call_site(), "#[derive(Store)] only works on structs")),
    };
    let (impl_g, ty_g, where_c) = input.generics.split_for_impl();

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
            sets.push(quote! {
                if self.#fname.with_untracked(|old| *old != #fname) {
                    self.#fname.set(#fname);
                }
            });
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
