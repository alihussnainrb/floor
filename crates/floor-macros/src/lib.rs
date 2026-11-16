//! The Floor framework's attributes. Each checks what it's given (the same parser as the build
//! step, `floor_build::attrs`) and leaves the function as it is: the build step reads the
//! attributes and registers the functions (docs/framework.md).

mod derive;

use proc_macro::TokenStream;
use quote::quote;

/// Describes a type for the TypeScript client, OpenAPI and zod, as serde writes it.
#[proc_macro_derive(Type, attributes(floor))]
pub fn derive_type(input: TokenStream) -> TokenStream {
    let input = syn::parse_macro_input!(input as syn::DeriveInput);
    match derive::expand(&input) {
        Ok(t) => t.into(),
        Err(e) => e.to_compile_error().into(),
    }
}

fn check(name: &str, attr: TokenStream, item: TokenStream) -> TokenStream {
    let f = match syn::parse::<syn::ItemFn>(item.clone()) {
        Ok(f) => f,
        Err(_) => {
            return syn::Error::new(
                proc_macro2::Span::call_site(),
                format!("#[{name}] goes on a function"),
            )
            .to_compile_error()
            .into();
        }
    };
    if let Err(e) = floor_build::attrs::parse(name, attr.into()) {
        let msg = e.to_string();
        return syn::Error::new_spanned(&f.sig.ident, msg)
            .to_compile_error()
            .into();
    }
    if f.sig.asyncness.is_none() || !matches!(f.vis, syn::Visibility::Public(_)) {
        return syn::Error::new_spanned(
            &f.sig.ident,
            format!("#[{name}] handlers are `pub async fn`"),
        )
        .to_compile_error()
        .into();
    }
    quote!(#f).into()
}

macro_rules! attribute {
    ($($name:ident),*) => {$(
        #[proc_macro_attribute]
        pub fn $name(attr: TokenStream, item: TokenStream) -> TokenStream {
            check(stringify!($name), attr, item)
        }
    )*};
}

attribute!(
    get, post, put, patch, delete, ws, mqtt, every, cron, device, job, background
);
