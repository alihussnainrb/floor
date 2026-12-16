//! The Floor framework's attributes and derive, used through the `floor` crate (`floor::get`,
//! `floor::prelude::*`): don't depend on this crate yourself.
//!
//! Each attribute checks what it's given, leaves the function as it is, and adds a hidden
//! `__floor_<attribute>_<function>(app, at)` beside it that registers the function with the
//! attribute's settings. The build step (`floor::build`) finds the functions in the backend's
//! files and calls those with where each one is: a route's path, or a trigger's name.

mod attrs;
mod derive;

use attrs::{Auth, Kind, Limits};
use proc_macro::TokenStream;
use quote::{format_ident, quote};

/// Describes a type for the TypeScript client, OpenAPI and zod, as serde writes it.
#[proc_macro_derive(Type, attributes(floor))]
pub fn derive_type(input: TokenStream) -> TokenStream {
    let input = syn::parse_macro_input!(input as syn::DeriveInput);
    match derive::expand(&input) {
        Ok(t) => t.into(),
        Err(e) => e.to_compile_error().into(),
    }
}

fn auth(a: &Auth) -> proc_macro2::TokenStream {
    match a {
        Auth::Public => quote!(::floor::Auth::Public),
        Auth::SignedIn => quote!(::floor::Auth::SignedIn),
        Auth::Roles(r) => quote!(::floor::Auth::Roles(&[#(#r),*])),
        Auth::Can(p) => quote!(::floor::Auth::Can(#p)),
        Auth::Device => quote!(::floor::Auth::Device),
    }
}

fn option<T: quote::ToTokens>(v: &Option<T>) -> proc_macro2::TokenStream {
    match v {
        Some(v) => quote!(::core::option::Option::Some(#v)),
        None => quote!(::core::option::Option::None),
    }
}

/// What registering `f` takes: `at` is the route's path or the trigger's name.
fn register(kind: &Kind, f: &syn::Ident) -> proc_macro2::TokenStream {
    match kind {
        Kind::Route {
            method,
            auth: a,
            limits,
        } => {
            let m = format_ident!("{}", method.to_uppercase());
            let a = auth(a);
            if *limits == Limits::default() {
                quote!(app.route(::floor::Method::#m, at, #a, #f);)
            } else if !limits.org && !limits.audit {
                let body = option(&limits.body);
                let timeout = option(&limits.timeout_ms);
                quote!(app.route_with(::floor::Method::#m, at, #a, ::floor::Limits { body: #body, timeout_ms: #timeout }, #f);)
            } else {
                let body = option(&limits.body);
                let timeout = option(&limits.timeout_ms);
                let (org, audit) = (limits.org, limits.audit);
                quote!(app.route_full(::floor::Method::#m, at, #a, ::floor::Limits { body: #body, timeout_ms: #timeout }, ::floor::RouteFlags { org: #org, audit: #audit }, #f);)
            }
        }
        Kind::Ws { auth: a } => {
            let a = auth(a);
            quote!(app.ws(at, #a, #f);)
        }
        Kind::Mqtt(filter) => quote!(let _ = at; app.mqtt(#filter, #f);),
        Kind::MqttBatch {
            filter,
            max,
            window_ms,
        } => quote!(let _ = at; app.mqtt_batch(#filter, #max, #window_ms, #f);),
        Kind::Before(prefix) => {
            let p = option(prefix);
            quote!(let _ = at; app.before(#p, #f);)
        }
        Kind::After(prefix) => {
            let p = option(prefix);
            quote!(let _ = at; app.after(#p, #f);)
        }
        Kind::Every(ms) => quote!(app.every(at, #ms, #f);),
        Kind::Cron { schedule, tz } => {
            let tz = option(tz);
            quote!(app.cron(at, #schedule, #tz, #f);)
        }
        Kind::Device(events) => quote!(let _ = at; app.device(&[#(#events),*], #f);),
        Kind::Event(patterns) => quote!(let _ = at; app.event(&[#(#patterns),*], #f);),
        Kind::Job { queue, concurrency } => {
            quote!(let _ = at; app.job(#queue, #concurrency, #f);)
        }
        Kind::Background => quote!(app.background(at, #f);),
    }
}

fn check(name: &str, attr: TokenStream, item: TokenStream) -> TokenStream {
    let f = match syn::parse::<syn::ItemFn>(item) {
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
    let kind = match attrs::parse(name, attr.into()) {
        Ok(k) => k,
        Err(e) => {
            return syn::Error::new_spanned(&f.sig.ident, e.to_string())
                .to_compile_error()
                .into();
        }
    };
    if f.sig.asyncness.is_none() || !matches!(f.vis, syn::Visibility::Public(_)) {
        return syn::Error::new_spanned(
            &f.sig.ident,
            format!("#[{name}] handlers are `pub async fn`"),
        )
        .to_compile_error()
        .into();
    }
    let ident = &f.sig.ident;
    let reg = format_ident!(
        "__floor_{}_{}",
        name,
        ident.to_string().trim_start_matches("r#")
    );
    let body = register(&kind, ident);
    quote! {
        #f

        #[doc(hidden)]
        #[allow(non_snake_case, clippy::all)]
        pub fn #reg(app: &mut ::floor::App, at: &'static str) {
            #body
        }
    }
    .into()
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
    get, post, put, patch, delete, ws, mqtt, every, cron, device, event, job, background, before,
    after
);
