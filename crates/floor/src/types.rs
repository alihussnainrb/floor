//! The shapes of what a backend takes and returns, for the TypeScript client, OpenAPI and zod.
//!
//! `#[derive(floor::Type)]` describes a struct or enum the way serde writes it (`rename`,
//! `rename_all`, `tag`, `untagged`, `default`, `skip`, `skip_serializing_if`). Primitives,
//! strings, `Option`, `Vec`, maps with string keys, tuples, `uuid::Uuid` and `serde_json::Value`
//! are described here. A field whose type isn't describable takes `#[floor(as = "string")]`
//! (or `number`, `integer`, `boolean`, `any`).

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

/// A value's shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Shape {
    Null,
    Boolean,
    Integer,
    Number,
    String,
    /// Anything (`serde_json::Value`).
    Any,
    /// A string with one value: an enum variant's name or a tag.
    Literal {
        value: String,
    },
    Optional {
        of: Box<Shape>,
    },
    List {
        of: Box<Shape>,
    },
    /// An object with string keys.
    Map {
        of: Box<Shape>,
    },
    Tuple {
        of: Vec<Shape>,
    },
    Object {
        fields: Vec<Field>,
    },
    /// One of these.
    Union {
        of: Vec<Shape>,
    },
    /// A named type, defined once.
    Named {
        name: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Field {
    pub name: String,
    pub shape: Shape,
    /// May be missing: `#[serde(default)]`, `skip_serializing_if`, or an `Option`.
    pub optional: bool,
}

/// The named types met while describing an app.
#[derive(Debug, Default, Clone)]
pub struct Registry {
    pub types: BTreeMap<String, Shape>,
    /// Name → the Rust type it was given to, so two types never share one.
    owners: HashMap<String, &'static str>,
    /// Rust type → the name it was given, when that isn't its own.
    given: HashMap<&'static str, String>,
    pub problems: Vec<String>,
}

impl Registry {
    /// Defines `name` (once) and refers to it. `rust` is `std::any::type_name::<Self>()`.
    ///
    /// Two route files may each have a `ListQuery`: the first (routes go in file order) keeps the
    /// name, and the others are named after their file as well (`GatewaysListQuery`). A name set
    /// with `#[floor(rename = "…")]` is never changed: two types asking for the same one is an
    /// error.
    pub fn named(
        &mut self,
        rust: &'static str,
        name: &str,
        define: impl FnOnce(&mut Self) -> Shape,
    ) -> Shape {
        if let Some(given) = self.given.get(rust) {
            return Shape::Named {
                name: given.clone(),
            };
        }
        let mut name = name.to_owned();
        if let Some(owner) = self.owners.get(&name).copied()
            && owner != rust
        {
            let free = (short_name(rust) == name)
                .then(|| qualified(rust, &name).find(|n| !self.owners.contains_key(n)))
                .flatten();
            match free {
                Some(free) => {
                    self.given.insert(rust, free.clone());
                    name = free;
                }
                None => self.problems.push(format!("two types are named {name} ({owner} and {rust}); rename one with #[floor(rename = \"…\")]")),
            }
        }
        if !self.owners.contains_key(&name) {
            self.owners.insert(name.clone(), rust);
            // A placeholder first, so a type that refers to itself ends.
            self.types.insert(name.clone(), Shape::Any);
            let shape = define(self);
            self.types.insert(name.clone(), shape);
        }
        Shape::Named { name }
    }
}

/// `gate::api::visits::index::ListQuery` → `ListQuery`. Generic arguments are left on.
fn short_name(rust: &str) -> &str {
    let end = rust.find('<').unwrap_or(rust.len());
    &rust[rust[..end].rfind("::").map_or(0, |i| i + 2)..]
}

/// Names for a type whose own is taken, from its module: `gate::api::visits::__id::ListQuery`
/// is `VisitsIdListQuery`, then `VisitsIdListQuery2`, ….
fn qualified<'a>(rust: &'a str, name: &'a str) -> impl Iterator<Item = String> + 'a {
    let end = rust.find('<').unwrap_or(rust.len());
    let path: String = rust[..end]
        .rsplit_once("::")
        .map_or("", |(module, _)| module)
        .split("::")
        .skip(1)
        .filter(|m| !matches!(*m, "api" | "on" | "jobs" | "index"))
        .flat_map(|m| m.trim_start_matches("r#").split('_'))
        .filter(|w| !w.is_empty())
        .map(|w| w[..1].to_ascii_uppercase() + &w[1..])
        .collect();
    let first = format!("{path}{name}");
    (1..1_000).map(move |n| match n {
        1 => first.clone(),
        n => format!("{first}{n}"),
    })
}

/// A type the client knows the shape of.
pub trait Type {
    fn shape(reg: &mut Registry) -> Shape;
}

macro_rules! simple {
    ($shape:expr => $($t:ty),*) => {$(
        impl Type for $t {
            fn shape(_: &mut Registry) -> Shape {
                $shape
            }
        }
    )*};
}

simple!(Shape::Boolean => bool);
simple!(Shape::Integer => i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize);
simple!(Shape::Number => f32, f64);
simple!(Shape::String => String, str, char, uuid::Uuid);
simple!(Shape::Any => serde_json::Value);
simple!(Shape::Null => ());

impl<T: Type + ?Sized> Type for &T {
    fn shape(reg: &mut Registry) -> Shape {
        T::shape(reg)
    }
}

impl<T: Type + ?Sized> Type for Box<T> {
    fn shape(reg: &mut Registry) -> Shape {
        T::shape(reg)
    }
}

impl<T: Type + ?Sized> Type for std::sync::Arc<T> {
    fn shape(reg: &mut Registry) -> Shape {
        T::shape(reg)
    }
}

impl<T: Type> Type for Option<T> {
    fn shape(reg: &mut Registry) -> Shape {
        Shape::Optional {
            of: Box::new(T::shape(reg)),
        }
    }
}

impl<T: Type> Type for Vec<T> {
    fn shape(reg: &mut Registry) -> Shape {
        Shape::List {
            of: Box::new(T::shape(reg)),
        }
    }
}

impl<T: Type> Type for [T] {
    fn shape(reg: &mut Registry) -> Shape {
        Shape::List {
            of: Box::new(T::shape(reg)),
        }
    }
}

impl<T: Type, const N: usize> Type for [T; N] {
    fn shape(reg: &mut Registry) -> Shape {
        Shape::List {
            of: Box::new(T::shape(reg)),
        }
    }
}

impl<T: Type> Type for std::collections::HashSet<T> {
    fn shape(reg: &mut Registry) -> Shape {
        Shape::List {
            of: Box::new(T::shape(reg)),
        }
    }
}

impl<T: Type> Type for std::collections::BTreeSet<T> {
    fn shape(reg: &mut Registry) -> Shape {
        Shape::List {
            of: Box::new(T::shape(reg)),
        }
    }
}

impl<V: Type, S> Type for HashMap<String, V, S> {
    fn shape(reg: &mut Registry) -> Shape {
        Shape::Map {
            of: Box::new(V::shape(reg)),
        }
    }
}

impl<V: Type> Type for BTreeMap<String, V> {
    fn shape(reg: &mut Registry) -> Shape {
        Shape::Map {
            of: Box::new(V::shape(reg)),
        }
    }
}

impl Type for serde_json::Map<String, serde_json::Value> {
    fn shape(_: &mut Registry) -> Shape {
        Shape::Map {
            of: Box::new(Shape::Any),
        }
    }
}

macro_rules! tuple {
    ($($t:ident),+) => {
        impl<$($t: Type),+> Type for ($($t,)+) {
            fn shape(reg: &mut Registry) -> Shape {
                Shape::Tuple { of: vec![$($t::shape(reg)),+] }
            }
        }
    };
}

tuple!(A);
tuple!(A, B);
tuple!(A, B, C);
tuple!(A, B, C, D);

/// For the derive: `#[floor(as = "string")]`.
#[doc(hidden)]
pub fn forced(kind: &str) -> Shape {
    match kind {
        "string" => Shape::String,
        "number" => Shape::Number,
        "integer" => Shape::Integer,
        "boolean" => Shape::Boolean,
        _ => Shape::Any,
    }
}

impl Shape {
    /// Whether an object of this shape may be left out entirely (every field optional).
    pub fn all_optional(&self, reg: &Registry) -> bool {
        match self {
            Shape::Object { fields } => fields.iter().all(|f| f.optional),
            Shape::Named { name } => reg.types.get(name).is_some_and(|s| s.all_optional(reg)),
            Shape::Optional { .. } | Shape::Null => true,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(reg: &mut Registry, rust: &'static str, name: &str) -> String {
        match reg.named(rust, name, |_| Shape::Null) {
            Shape::Named { name } => name,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn two_files_may_name_a_type_the_same() {
        let mut reg = Registry::default();
        let mut name = |rust| named(&mut reg, rust, "ListQuery");
        assert_eq!(name("gate::api::alerts::index::ListQuery"), "ListQuery");
        assert_eq!(name("gate::api::gates::index::ListQuery"), "GatesListQuery");
        assert_eq!(
            name("gate::api::gates::__id::open_all::ListQuery"),
            "GatesIdOpenAllListQuery"
        );
        // Met again, each keeps its name.
        assert_eq!(name("gate::api::alerts::index::ListQuery"), "ListQuery");
        assert_eq!(name("gate::api::gates::index::ListQuery"), "GatesListQuery");
        // `api/index.rs` has no module to add: a number.
        assert_eq!(name("gate::api::index::ListQuery"), "ListQuery2");
        assert_eq!(reg.types.len(), 4);
        assert!(reg.problems.is_empty(), "{:?}", reg.problems);
    }

    #[test]
    fn a_name_someone_chose_is_never_changed() {
        let mut reg = Registry::default();
        named(&mut reg, "gate::model::Visit", "Visit");
        named(&mut reg, "gate::api::visits::Row", "Visit");
        assert_eq!(reg.problems.len(), 1);
        assert!(reg.problems[0].contains("two types are named Visit"));
    }
}
