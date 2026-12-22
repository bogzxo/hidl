#![doc=include_str!("../../../../docs/agent/runtime/bindings.md")]
use proc_macro::TokenStream;
use proc_macro2::TokenStream as Tokens;
use quote::quote;
use syn::{
    Error, Fields, FnArg, Ident, Item, ItemStruct, Pat, ReturnType, parse_macro_input,
    spanned::Spanned,
};

/// Export a free function or nominal host type on exactly one route.
#[proc_macro_attribute]
pub fn export(attr: TokenStream, input: TokenStream) -> TokenStream {
    let mode = match syn::parse::<Ident>(attr) {
        Ok(m) if m == "effect" => quote!(::hidl_runtime::bindings::Kind::Effect),
        Ok(m) if m == "engine" => quote!(::hidl_runtime::bindings::Kind::Engine),
        _ => {
            return Error::new(
                proc_macro2::Span::call_site(),
                "expected exactly one HIDL binding route: effect or engine",
            )
            .into_compile_error()
            .into();
        }
    };
    let item = parse_macro_input!(input as Item);
    expand(item, mode)
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

fn expand(item: Item, mode: Tokens) -> syn::Result<Tokens> {
    let api = quote!(::hidl_runtime::bindings);
    match item {
        Item::Struct(s) => {
            if !s.generics.params.is_empty() {
                return Err(Error::new(s.generics.span(), "export a concrete host type"));
            }
            let name = &s.ident;
            let simple = name.to_string();
            let mut kind = String::new();
            for (index, c) in simple.chars().enumerate() {
                if index != 0 && c.is_uppercase() {
                    kind.push('_');
                }
                kind.extend(c.to_lowercase());
            }
            Ok(quote! {
                #s
                impl #api::HostType for #name {
                    const NAME:&'static str=#kind;
                    const KIND:#api::Kind=#mode;
                }
            })
        }
        Item::Fn(f) => {
            let sig = &f.sig;
            if sig.asyncness.is_some()
                || sig.unsafety.is_some()
                || sig.abi.is_some()
                || sig.variadic.is_some()
                || !sig.generics.params.is_empty()
            {
                return Err(Error::new(
                    sig.span(),
                    "expected a safe, synchronous, non-generic Rust function",
                ));
            }
            let mut args = vec![];
            let mut params = vec![];
            for (index, arg) in sig.inputs.iter().enumerate() {
                let FnArg::Typed(arg) = arg else {
                    return Err(Error::new(
                        arg.span(),
                        "export free functions without a receiver",
                    ));
                };
                let Pat::Ident(pat) = &*arg.pat else {
                    return Err(Error::new(arg.span(), "use a named HIDL parameter"));
                };
                let name = &pat.ident;
                let ty = &arg.ty;
                params.push(quote!((stringify!(#name),<#ty as #api::Abi>::NAME)));
                args.push(
                    quote!(<#ty as #api::Abi>::read(__bindings,__heap,&__args[#index],#index)?),
                );
            }
            let name = &sig.ident;
            let vis = &f.vis;
            let result = match &sig.output {
                ReturnType::Default => quote!(()),
                ReturnType::Type(_, ty) => quote!(#ty),
            };
            Ok(quote! {
                #f
                #vis mod #name{
                    #[allow(unused_imports)]
                    use super::*;
                    pub const EXPORT:#api::Export=#api::Export::new(stringify!(#name),#mode,
                        &[#(#params),*],<#result as #api::Abi>::NAME,
                        |__bindings,__heap,__args|{
                            let __result=super::#name(#(#args),*);
                            ::core::result::Result::Ok(<#result as #api::Abi>::write(__result))
                        });
                    /// Export JSON metadata for `hidl-services` (IS11).
                    pub fn metadata_json()->::std::string::String{
                        EXPORT.to_json()
                    }
                }
            })
        }
        _ => Err(Error::new(
            item.span(),
            "export a free function or a host struct",
        )),
    }
}

/// Generate a checked, typed Rust view of the host's named components.
#[proc_macro_attribute]
pub fn contract(attr: TokenStream, input: TokenStream) -> TokenStream {
    if !attr.is_empty() {
        return Error::new(
            proc_macro2::Span::call_site(),
            "contract takes no arguments",
        )
        .into_compile_error()
        .into();
    }
    let mut item = parse_macro_input!(input as ItemStruct);
    let name = &item.ident;
    let Fields::Named(fields) = &mut item.fields else {
        return Error::new(name.span(), "contract requires named fields")
            .into_compile_error()
            .into();
    };
    if !item.generics.params.is_empty() {
        return Error::new(name.span(), "contract must be concrete")
            .into_compile_error()
            .into();
    }
    let mut inits = vec![];
    let mut metadata = vec![];
    for f in &mut fields.named {
        let id = f.ident.as_ref().unwrap();
        let ty = &f.ty;
        inits.push(quote!(#id:__bindings.resolve::<#ty>(__heap,stringify!(#id))?));
        metadata.push(quote!((stringify!(#id),<#ty as ::hidl_runtime::bindings::HostType>::NAME)));
        f.ty = syn::parse_quote!(::hidl_runtime::bindings::Bound<#ty>);
    }
    quote!{
        #item
        impl #name{
            pub const EXPECTS:&'static [(&'static str,&'static str)]=&[#(#metadata),*];
            pub fn resolve(__bindings:&::hidl_runtime::bindings::Bindings,__heap:&::hidl_runtime::Heap)->::hidl_runtime::bindings::Result<Self>{
                ::core::result::Result::Ok(Self{#(#inits),*})
            }
            /// Export this contract's `expects` metadata as JSON for `hidl-services` (IS23).
            pub fn metadata_json()->::std::string::String{
                let mut __b=::hidl_runtime::bindings::Bindings::default();
                __b.register_contract(stringify!(#name),Self::EXPECTS);
                __b.metadata_json()
            }
        }
    }.into()
}
