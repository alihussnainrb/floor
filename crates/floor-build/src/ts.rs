//! TypeScript handlers: `api/**/*.ts` (and `lib/**/*.ts` they import) stripped of their types
//! (`deno_ast`, feature `ts`) and embedded in the backend; each `export const GET = route({…}, …)`
//! becomes a route next to the Rust ones.

use std::path::{Path, PathBuf};

use crate::attrs::{Auth, Limits};
#[cfg(feature = "ts")]
use crate::attrs::{duration_ms, size_bytes};

#[cfg(feature = "ts")]
const METHODS: [&str; 5] = ["GET", "POST", "PUT", "PATCH", "DELETE"];

/// A TypeScript route.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TsRoute {
    pub method: String,
    pub path: String,
    pub auth: Auth,
    pub limits: Limits,
    /// "GET /api/x": its name in the bundle.
    pub key: String,
    /// The index of its file in `TsBuild::modules`.
    pub module: usize,
}

/// The JavaScript to embed and the routes it serves.
#[derive(Debug, Default)]
pub struct TsBuild {
    /// (`file:///api/x.ts`, its JavaScript)
    pub modules: Vec<(String, String)>,
    pub routes: Vec<TsRoute>,
    pub entry: String,
}

fn sources(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                walk(&p, out);
            } else if p
                .extension()
                .is_some_and(|x| x == "ts" || x == "js" || x == "mts" || x == "mjs")
                && !p.to_string_lossy().ends_with(".d.ts")
            {
                out.push(p);
            }
        }
    }
    let mut out = vec![];
    for top in ["api", "lib"] {
        walk(&root.join(top), &mut out);
    }
    out
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}

/// The crate's TypeScript, or None when it has none.
pub fn collect(root: &Path) -> Result<Option<TsBuild>, String> {
    let files = sources(root);
    if files.is_empty() {
        return Ok(None);
    }
    build(root, &files).map(Some)
}

#[cfg(not(feature = "ts"))]
fn build(root: &Path, files: &[PathBuf]) -> Result<TsBuild, String> {
    Err(format!(
        "{}: TypeScript handlers need floor-build's `ts` feature and floor's `js` feature in Cargo.toml",
        rel(root, &files[0])
    ))
}

#[cfg(feature = "ts")]
fn build(root: &Path, files: &[PathBuf]) -> Result<TsBuild, String> {
    use deno_ast::swc::ast;
    use deno_ast::{
        EmitOptions, MediaType, ParseParams, ProgramRef, TranspileModuleOptions, TranspileOptions,
    };

    let mut out = TsBuild::default();
    for file in files {
        let name = rel(root, file);
        let specifier = format!("file:///{name}");
        let text = std::fs::read_to_string(file).map_err(|e| format!("{name}: {e}"))?;
        let parsed = deno_ast::parse_module(ParseParams {
            specifier: deno_ast::ModuleSpecifier::parse(&specifier)
                .map_err(|e| format!("{name}: {e}"))?,
            text: text.into(),
            media_type: MediaType::from_path(file),
            capture_tokens: false,
            scope_analysis: false,
            maybe_syntax: None,
        })
        .map_err(|e| format!("{name}: {e}"))?;

        // Its routes, from `export const GET = route({ can: "x:y" }, …)` in api/.
        if name.starts_with("api/")
            && let ProgramRef::Module(module) = parsed.program_ref()
        {
            let path = crate::route_path(file, root);
            for item in &module.body {
                let ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportDecl(export)) = item else {
                    continue;
                };
                let ast::Decl::Var(var) = &export.decl else {
                    continue;
                };
                for d in &var.decls {
                    let ast::Pat::Ident(id) = &d.name else {
                        continue;
                    };
                    let method = id.id.sym.to_string();
                    if !METHODS.contains(&method.as_str()) {
                        continue;
                    }
                    let wrong = || {
                        format!(
                            "{name}: write `export const {method} = route({{ can: \"…\" }}, async (cx, req) => …)`"
                        )
                    };
                    let Some(ast::Expr::Call(call)) = d.init.as_deref() else {
                        return Err(wrong());
                    };
                    let ast::Callee::Expr(callee) = &call.callee else {
                        return Err(wrong());
                    };
                    let ast::Expr::Ident(f) = callee.as_ref() else {
                        return Err(wrong());
                    };
                    if &*f.sym != "route" || call.args.len() != 2 {
                        return Err(wrong());
                    }
                    let ast::Expr::Object(spec) = call.args[0].expr.as_ref() else {
                        return Err(wrong());
                    };
                    let (auth, limits) =
                        route_spec(spec).map_err(|e| format!("{name}: {method}: {e}"))?;
                    out.routes.push(TsRoute {
                        key: format!("{method} {path}"),
                        module: out.modules.len(),
                        method,
                        path: path.clone(),
                        auth,
                        limits,
                    });
                }
            }
        }

        let js = parsed
            .transpile(
                &TranspileOptions::default(),
                &TranspileModuleOptions::default(),
                &EmitOptions::default(),
            )
            .map_err(|e| format!("{name}: {e}"))?
            .into_source()
            .text;
        out.modules.push((specifier, js));
    }

    let mut entry = String::from(
        "import { serve } from \"floor:app\";
",
    );
    let mut table = String::new();
    for (i, (spec, _)) in out.modules.iter().enumerate() {
        entry.push_str(&format!(
            "import * as m{i} from {spec:?};
"
        ));
    }
    for r in &out.routes {
        table.push_str(&format!(
            "  {:?}: m{}.{},
",
            r.key, r.module, r.method
        ));
    }
    entry.push_str(&format!(
        "serve({{
{table}}});
"
    ));
    out.entry = entry;
    Ok(out)
}

/// `{ can: "notes:read" }`, `{ signed_in: true }`, `{ role: "admin" }`, … and `body`, `timeout`.
#[cfg(feature = "ts")]
fn route_spec(spec: &deno_ast::swc::ast::ObjectLit) -> Result<(Auth, Limits), String> {
    use deno_ast::swc::ast;
    let mut auth = None;
    let mut limits = Limits::default();
    let mut set = |a: Auth| {
        if auth.replace(a).is_some() {
            Err("say who may call it once".to_owned())
        } else {
            Ok(())
        }
    };
    for p in &spec.props {
        let ast::PropOrSpread::Prop(p) = p else {
            return Err("no spreads in a route's spec".into());
        };
        let ast::Prop::KeyValue(kv) = p.as_ref() else {
            return Err("write key: value".into());
        };
        let key = match &kv.key {
            ast::PropName::Ident(i) => i.sym.to_string(),
            ast::PropName::Str(s) => s.value.to_string_lossy().into_owned(),
            _ => return Err("a route's spec has plain keys".into()),
        };
        let text = || match kv.value.as_ref() {
            ast::Expr::Lit(ast::Lit::Str(s)) => Ok(s.value.to_string_lossy().into_owned()),
            _ => Err(format!("{key} is a string")),
        };
        let flag = || matches!(kv.value.as_ref(), ast::Expr::Lit(ast::Lit::Bool(b)) if b.value);
        match key.as_str() {
            "public" if flag() => set(Auth::Public)?,
            "signed_in" | "signedIn" if flag() => set(Auth::SignedIn)?,
            "device" if flag() => set(Auth::Device)?,
            "role" | "roles" => {
                let roles: Vec<String> = text()?
                    .split(',')
                    .map(|r| r.trim().to_owned())
                    .filter(|r| !r.is_empty())
                    .collect();
                if roles.is_empty() {
                    return Err("name at least one role".into());
                }
                set(Auth::Roles(roles))?
            }
            "can" => {
                let c = text()?;
                match c.split_once(':') {
                    Some((r, a)) if !r.is_empty() && !a.is_empty() && !a.contains(':') => {
                        set(Auth::Can(c))?
                    }
                    _ => return Err(format!("{c:?} isn't resource:action")),
                }
            }
            "body" => limits.body = Some(size_bytes(&text()?)?),
            "timeout" => limits.timeout_ms = Some(duration_ms(&text()?)?),
            other => {
                return Err(format!(
                    "{other:?} isn't public, signed_in, device, role, can, body or timeout"
                ));
            }
        }
    }
    let auth = auth.ok_or("say who may call it: public, signed_in, device, role or can")?;
    Ok((auth, limits))
}
