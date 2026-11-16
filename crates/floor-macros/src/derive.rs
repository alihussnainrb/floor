//! `#[derive(floor::Type)]`: a type's shape, the way serde writes it.

use proc_macro2::TokenStream;
use quote::quote;
use syn::meta::ParseNestedMeta;
use syn::{Data, DeriveInput, Fields, LitStr, Token};

#[derive(Default)]
struct Container {
    rename: Option<String>,
    rename_all: Option<String>,
    tag: Option<String>,
    content: Option<String>,
    untagged: bool,
}

#[derive(Default)]
struct FieldAttrs {
    rename: Option<String>,
    skip: bool,
    skip_serializing: bool,
    skip_deserializing: bool,
    optional: bool,
    flatten: bool,
    custom: bool,
    forced: Option<String>,
}

/// Skips a serde attribute this derive doesn't need (`with = "…"`, `alias = "…"`, …).
fn skip(meta: &ParseNestedMeta) -> syn::Result<()> {
    if meta.input.peek(Token![=]) {
        let _: syn::Expr = meta.value()?.parse()?;
    } else if meta.input.peek(syn::token::Paren) {
        let content;
        syn::parenthesized!(content in meta.input);
        let _: TokenStream = content.parse()?;
    }
    Ok(())
}

fn string(meta: &ParseNestedMeta) -> syn::Result<String> {
    Ok(meta.value()?.parse::<LitStr>()?.value())
}

fn container(attrs: &[syn::Attribute]) -> syn::Result<Container> {
    let mut c = Container::default();
    for a in attrs {
        if a.path().is_ident("serde") {
            a.parse_nested_meta(|m| {
                if m.path.is_ident("rename") && m.input.peek(Token![=]) {
                    c.rename = Some(string(&m)?);
                } else if m.path.is_ident("rename_all") && m.input.peek(Token![=]) {
                    c.rename_all = Some(string(&m)?);
                } else if m.path.is_ident("tag") {
                    c.tag = Some(string(&m)?);
                } else if m.path.is_ident("content") {
                    c.content = Some(string(&m)?);
                } else if m.path.is_ident("untagged") {
                    c.untagged = true;
                } else if m.path.is_ident("transparent")
                    || m.path.is_ident("rename_all_fields")
                    || m.path.is_ident("remote")
                {
                    return Err(m.error("floor::Type doesn't describe this serde attribute yet"));
                } else {
                    skip(&m)?;
                }
                Ok(())
            })?;
        } else if a.path().is_ident("floor") {
            a.parse_nested_meta(|m| {
                if m.path.is_ident("rename") {
                    c.rename = Some(string(&m)?);
                    Ok(())
                } else {
                    Err(m.error("on a type, #[floor] takes rename = \"…\""))
                }
            })?;
        }
    }
    Ok(c)
}

fn field_attrs(attrs: &[syn::Attribute]) -> syn::Result<FieldAttrs> {
    let mut f = FieldAttrs::default();
    for a in attrs {
        if a.path().is_ident("serde") {
            a.parse_nested_meta(|m| {
                if m.path.is_ident("rename") && m.input.peek(Token![=]) {
                    f.rename = Some(string(&m)?);
                } else if m.path.is_ident("skip") {
                    f.skip = true;
                } else if m.path.is_ident("skip_serializing") {
                    f.skip_serializing = true;
                } else if m.path.is_ident("skip_deserializing") {
                    f.skip_deserializing = true;
                } else if m.path.is_ident("default") || m.path.is_ident("skip_serializing_if") {
                    f.optional = true;
                    skip(&m)?;
                } else if m.path.is_ident("flatten") {
                    f.flatten = true;
                } else if m.path.is_ident("with")
                    || m.path.is_ident("serialize_with")
                    || m.path.is_ident("deserialize_with")
                {
                    f.custom = true;
                    skip(&m)?;
                } else {
                    skip(&m)?;
                }
                Ok(())
            })?;
        } else if a.path().is_ident("floor") {
            a.parse_nested_meta(|m| {
                if m.path.is_ident("as") {
                    let kind = string(&m)?;
                    if !["string", "number", "integer", "boolean", "any"].contains(&kind.as_str()) {
                        return Err(m.error("as is string, number, integer, boolean or any"));
                    }
                    f.forced = Some(kind);
                    Ok(())
                } else {
                    Err(m.error("on a field, #[floor] takes as = \"string\" (or number, integer, boolean, any)"))
                }
            })?;
        }
    }
    Ok(f)
}

/// serde's `rename_all` for a field name (snake_case in Rust).
fn rename_field(name: &str, rule: &str) -> String {
    match rule {
        "UPPERCASE" | "SCREAMING_SNAKE_CASE" => name.to_ascii_uppercase(),
        "PascalCase" | "camelCase" => {
            let mut out = String::new();
            let mut up = rule == "PascalCase";
            for c in name.chars() {
                if c == '_' {
                    up = true;
                } else if up {
                    out.extend(c.to_uppercase());
                    up = false;
                } else {
                    out.push(c);
                }
            }
            out
        }
        "kebab-case" => name.replace('_', "-"),
        "SCREAMING-KEBAB-CASE" => name.to_ascii_uppercase().replace('_', "-"),
        _ => name.to_owned(),
    }
}

/// serde's `rename_all` for a variant name (PascalCase in Rust).
fn rename_variant(name: &str, rule: &str) -> String {
    let snake = || {
        let mut out = String::new();
        for (i, c) in name.char_indices() {
            if i > 0 && c.is_uppercase() {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        }
        out
    };
    match rule {
        "lowercase" => name.to_ascii_lowercase(),
        "UPPERCASE" => name.to_ascii_uppercase(),
        "camelCase" => {
            let mut c = name.chars();
            c.next()
                .map(|f| f.to_lowercase().chain(c).collect())
                .unwrap_or_default()
        }
        "snake_case" => snake(),
        "SCREAMING_SNAKE_CASE" => snake().to_ascii_uppercase(),
        "kebab-case" => snake().replace('_', "-"),
        "SCREAMING-KEBAB-CASE" => snake().to_ascii_uppercase().replace('_', "-"),
        _ => name.to_owned(),
    }
}

fn is_option(ty: &syn::Type) -> bool {
    matches!(ty, syn::Type::Path(p) if p.path.segments.last().is_some_and(|s| s.ident == "Option"))
}

fn shape_of(ty: &syn::Type, forced: &Option<String>) -> TokenStream {
    match forced {
        Some(k) => quote!(::floor::types::forced(#k)),
        None => quote!(<#ty as ::floor::types::Type>::shape(reg)),
    }
}

/// An object's fields (`Shape::Object`).
fn object(fields: &syn::FieldsNamed, rename_all: Option<&str>) -> syn::Result<TokenStream> {
    let mut out = Vec::new();
    for f in &fields.named {
        let a = field_attrs(&f.attrs)?;
        if a.skip || (a.skip_serializing && a.skip_deserializing) {
            continue;
        }
        if a.flatten {
            return Err(syn::Error::new_spanned(
                f,
                "floor::Type doesn't describe #[serde(flatten)] yet",
            ));
        }
        if a.custom && a.forced.is_none() {
            return Err(syn::Error::new_spanned(
                f,
                "this field is written by custom serde code: say its shape with #[floor(as = \"string\")]",
            ));
        }
        let ident = f.ident.as_ref().expect("named").to_string();
        let ident = ident.strip_prefix("r#").unwrap_or(&ident).to_owned();
        let name = a
            .rename
            .clone()
            .unwrap_or_else(|| rename_all.map_or(ident.clone(), |r| rename_field(&ident, r)));
        let shape = shape_of(&f.ty, &a.forced);
        let optional = a.optional || a.skip_serializing || a.skip_deserializing || is_option(&f.ty);
        out.push(quote!(::floor::types::Field { name: #name.to_owned(), shape: #shape, optional: #optional }));
    }
    Ok(quote!(::floor::types::Shape::Object {
        fields: vec![#(#out),*]
    }))
}

fn unnamed(fields: &syn::FieldsUnnamed) -> syn::Result<TokenStream> {
    let mut shapes = Vec::new();
    for f in &fields.unnamed {
        let a = field_attrs(&f.attrs)?;
        if a.custom && a.forced.is_none() {
            return Err(syn::Error::new_spanned(
                f,
                "this field is written by custom serde code: say its shape with #[floor(as = \"string\")]",
            ));
        }
        shapes.push(shape_of(&f.ty, &a.forced));
    }
    // A newtype is its inner type, as serde writes it.
    if shapes.len() == 1 {
        return Ok(shapes.remove(0));
    }
    Ok(quote!(::floor::types::Shape::Tuple {
        of: vec![#(#shapes),*]
    }))
}

fn lit(s: &str) -> TokenStream {
    quote!(::floor::types::Shape::Literal { value: #s.to_owned() })
}

fn field(name: &str, shape: TokenStream) -> TokenStream {
    quote!(::floor::types::Field { name: #name.to_owned(), shape: #shape, optional: false })
}

pub fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            "floor::Type doesn't describe generic types yet",
        ));
    }
    let ident = &input.ident;
    let c = container(&input.attrs)?;
    let name = c.rename.clone().unwrap_or_else(|| ident.to_string());
    let body = match &input.data {
        Data::Struct(s) => match &s.fields {
            Fields::Named(f) => object(f, c.rename_all.as_deref())?,
            Fields::Unnamed(f) => unnamed(f)?,
            Fields::Unit => quote!(::floor::types::Shape::Null),
        },
        Data::Enum(e) => {
            let mut variants = Vec::new();
            for v in &e.variants {
                let a = field_attrs(&v.attrs)?;
                if a.skip || a.skip_serializing {
                    continue;
                }
                let vname = a.rename.clone().unwrap_or_else(|| {
                    let n = v.ident.to_string();
                    c.rename_all
                        .as_deref()
                        .map_or(n.clone(), |r| rename_variant(&n, r))
                });
                let inner = match &v.fields {
                    Fields::Named(f) => Some(object(f, None)?),
                    Fields::Unnamed(f) => Some(unnamed(f)?),
                    Fields::Unit => None,
                };
                let tag_field = |t: &str| field(t, lit(&vname));
                variants.push(match (&c.untagged, &c.tag, &c.content, inner) {
                    (true, _, _, None) => quote!(::floor::types::Shape::Null),
                    (true, _, _, Some(s)) => s,
                    (false, Some(t), _, None) => {
                        let tf = tag_field(t);
                        quote!(::floor::types::Shape::Object { fields: vec![#tf] })
                    }
                    (false, Some(t), Some(content), Some(s)) => {
                        let tf = tag_field(t);
                        let cf = field(content, s);
                        quote!(::floor::types::Shape::Object { fields: vec![#tf, #cf] })
                    }
                    (false, Some(t), None, Some(_)) => {
                        let Fields::Named(f) = &v.fields else {
                            return Err(syn::Error::new_spanned(v, "an internally tagged variant must have named fields"));
                        };
                        let tf = tag_field(t);
                        let obj = object(f, None)?;
                        quote!({
                            let mut fields = vec![#tf];
                            if let ::floor::types::Shape::Object { fields: f } = #obj { fields.extend(f); }
                            ::floor::types::Shape::Object { fields }
                        })
                    }
                    (false, None, _, None) => lit(&vname),
                    (false, None, _, Some(s)) => {
                        let f = field(&vname, s);
                        quote!(::floor::types::Shape::Object { fields: vec![#f] })
                    }
                });
            }
            quote!(::floor::types::Shape::Union {
                of: vec![#(#variants),*]
            })
        }
        Data::Union(u) => {
            return Err(syn::Error::new_spanned(
                u.union_token,
                "floor::Type doesn't describe unions",
            ));
        }
    };
    Ok(quote! {
        impl ::floor::types::Type for #ident {
            fn shape(reg: &mut ::floor::types::Registry) -> ::floor::types::Shape {
                reg.named(::std::any::type_name::<Self>(), #name, |reg| { let _ = &reg; #body })
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renames_follow_serde() {
        assert_eq!(rename_field("plate_number", "camelCase"), "plateNumber");
        assert_eq!(rename_field("plate_number", "PascalCase"), "PlateNumber");
        assert_eq!(rename_field("plate_number", "kebab-case"), "plate-number");
        assert_eq!(rename_variant("ExitOnly", "snake_case"), "exit_only");
        assert_eq!(rename_variant("ExitOnly", "camelCase"), "exitOnly");
        assert_eq!(
            rename_variant("ExitOnly", "SCREAMING-KEBAB-CASE"),
            "EXIT-ONLY"
        );
        assert_eq!(rename_variant("ExitOnly", "lowercase"), "exitonly");
    }
}
