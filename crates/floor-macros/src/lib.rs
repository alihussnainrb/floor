//! The Floor framework's attributes. Each checks what it's given (the same parser as the build
//! step, `floor_build::attrs`) and leaves the function as it is: the build step reads the
//! attributes and registers the functions (docs/framework.md).

use proc_macro::TokenStream;
use quote::quote;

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
    get, post, put, patch, delete, mqtt, every, device, job, background
);
