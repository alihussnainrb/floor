//! The dashboard's side of a backend, from what the app registered: a typed TypeScript client
//! (`floor.gen.ts`), an OpenAPI 3.1 document, and zod schemas.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde_json::{Value, json};

use crate::app::{App, Auth, Route};
use crate::handler::{Input, Output};
use crate::types::{Field, Registry, Shape};

impl App {
    /// `floor.gen.ts`: the dashboard's typed client.
    pub fn typescript(&self) -> String {
        typescript(self)
    }

    /// The backend as an OpenAPI 3.1 document.
    pub fn openapi(&self) -> Value {
        openapi(self)
    }

    /// zod schemas for its types; `client` is where `floor.gen.ts` is, as an import path.
    pub fn zod(&self, client: &str) -> String {
        zod_schemas(self, client)
    }
}

fn ident_ok(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
        && !s.starts_with(|c: char| c.is_ascii_digit())
}

/// A property key: bare when it can be.
fn key(s: &str) -> String {
    if ident_ok(s) {
        s.to_owned()
    } else {
        format!("{s:?}")
    }
}

fn js_ident(s: &str) -> String {
    let mut out: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if out.is_empty() || out.starts_with(|c: char| c.is_ascii_digit()) {
        out.insert(0, '_');
    }
    out
}

// ---------------------------------------------------------------- TypeScript types

fn ts(shape: &Shape) -> String {
    match shape {
        Shape::Null => "null".into(),
        Shape::Boolean => "boolean".into(),
        Shape::Integer | Shape::Number => "number".into(),
        Shape::String => "string".into(),
        Shape::Any => "unknown".into(),
        Shape::Literal { value } => format!("{value:?}"),
        Shape::Optional { of } => format!("{} | null", ts(of)),
        Shape::List { of } => format!("Array<{}>", ts(of)),
        Shape::Map { of } => format!("Record<string, {}>", ts(of)),
        Shape::Tuple { of } => format!("[{}]", of.iter().map(ts).collect::<Vec<_>>().join(", ")),
        Shape::Object { fields } => {
            if fields.is_empty() {
                return "Record<string, never>".into();
            }
            let fs: Vec<String> = fields
                .iter()
                .map(|f| {
                    format!(
                        "{}{}: {}",
                        key(&f.name),
                        if f.optional { "?" } else { "" },
                        ts(&f.shape)
                    )
                })
                .collect();
            format!("{{ {} }}", fs.join("; "))
        }
        Shape::Union { of } if of.is_empty() => "never".into(),
        Shape::Union { of } => of.iter().map(ts).collect::<Vec<_>>().join(" | "),
        Shape::Named { name } => name.clone(),
    }
}

fn ts_declaration(name: &str, shape: &Shape) -> String {
    match shape {
        Shape::Object { fields } if !fields.is_empty() => {
            let mut s = format!("export interface {name} {{\n");
            for f in fields {
                let _ = writeln!(
                    s,
                    "  {}{}: {}",
                    key(&f.name),
                    if f.optional { "?" } else { "" },
                    ts(&f.shape)
                );
            }
            s.push_str("}\n");
            s
        }
        other => format!("export type {name} = {}\n", ts(other)),
    }
}

/// The named type's fields, when it's an object.
fn fields_of<'a>(shape: &'a Shape, reg: &'a Registry) -> Option<&'a [Field]> {
    match shape {
        Shape::Object { fields } => Some(fields),
        Shape::Named { name } => reg.types.get(name).and_then(|s| fields_of(s, reg)),
        _ => None,
    }
}

// ---------------------------------------------------------------- routes

/// `/api/visits/{id}` → (["visits", "$id"], ["id"]).
fn route_keys(path: &str) -> (Vec<String>, Vec<String>) {
    let mut keys = Vec::new();
    let mut params = Vec::new();
    for seg in path.trim_start_matches('/').split('/').skip(1) {
        if let Some(p) = seg.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            let p = p.trim_start_matches('*');
            keys.push(format!("${}", js_ident(p)));
            params.push(p.to_owned());
        } else if !seg.is_empty() {
            keys.push(seg.to_owned());
        }
    }
    (keys, params)
}

fn param_types(r: &Route, params: &[String], reg: &Registry) -> Vec<String> {
    let shape = r.inputs.iter().find_map(|i| match i {
        Input::Path { shape } => Some(shape),
        _ => None,
    });
    let one = |s: &Shape| match s {
        Shape::Integer | Shape::Number => "number".to_owned(),
        _ => "string".to_owned(),
    };
    match shape {
        None => vec!["string".into(); params.len()],
        Some(Shape::Tuple { of }) => (0..params.len())
            .map(|i| of.get(i).map_or("string".into(), one))
            .collect(),
        Some(s) if params.len() == 1 && fields_of(s, reg).is_none() => vec![one(s)],
        Some(s) => {
            let fields = fields_of(s, reg).unwrap_or(&[]);
            params
                .iter()
                .map(|p| {
                    fields
                        .iter()
                        .find(|f| &f.name == p)
                        .map_or("string".into(), |f| one(&f.shape))
                })
                .collect()
        }
    }
}

#[derive(Default)]
struct Node {
    children: BTreeMap<String, Node>,
    methods: Vec<(String, String)>,
}

fn route_fn(r: &Route, reg: &Registry) -> (Vec<String>, String) {
    let (keys, params) = route_keys(r.path);
    let types = param_types(r, &params, reg);
    let mut args: Vec<String> = params
        .iter()
        .zip(&types)
        .map(|(p, t)| format!("{}: {t}", js_ident(p)))
        .collect();
    let mut pass = Vec::new();
    for i in &r.inputs {
        match i {
            Input::Body { shape } => {
                args.push(format!("body: {}", ts(shape)));
                pass.push("body");
            }
            Input::Query { shape } => {
                let opt = if shape.all_optional(reg) { "?" } else { "" };
                args.push(format!("query{opt}: {}", ts(shape)));
                pass.push("query");
            }
            Input::Bytes => {
                args.push("body: Blob | ArrayBuffer | string".into());
                pass.push("raw: body");
            }
            Input::Form => {
                args.push("body: FormData".into());
                pass.push("raw: body");
            }
            Input::Path { .. } | Input::Other => {}
        }
    }
    args.push("options?: CallOptions".into());
    let (ret, kind) = match &r.output {
        Output::Json { shape, .. } => (ts(shape), "json"),
        Output::Text => ("string".into(), "text"),
        Output::Empty => ("void".into(), "empty"),
        Output::Unknown => ("Response".into(), "raw"),
    };
    let mut url = String::new();
    for seg in r.path.split('/').filter(|s| !s.is_empty()) {
        url.push('/');
        match seg.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            Some(p) if p.starts_with('*') => {
                let _ = write!(
                    url,
                    "${{encodeURI(String({}))}}",
                    js_ident(p.trim_start_matches('*'))
                );
            }
            Some(p) => {
                let _ = write!(url, "${{encodeURIComponent(String({}))}}", js_ident(p));
            }
            None => url.push_str(seg),
        }
    }
    pass.push("...options");
    let code = format!(
        "({}) => call<{ret}>({:?}, `{url}`, {kind:?}, {{ {} }})",
        args.join(", "),
        r.method.as_str(),
        pass.join(", ")
    );
    (keys, code)
}

fn emit_node(out: &mut String, node: &Node, depth: usize) {
    let pad = "  ".repeat(depth);
    for (m, code) in &node.methods {
        let _ = writeln!(out, "{pad}{m}: {code},");
    }
    for (k, child) in &node.children {
        let _ = writeln!(out, "{pad}{}: {{", key(k));
        emit_node(out, child, depth + 1);
        let _ = writeln!(out, "{pad}}},");
    }
}

const RUNTIME: &str = r#"export interface ClientOptions {
  /** Where the API is: '' (the same origin, the default) or e.g. 'https://access-control.example.com'. */
  baseUrl?: string
  /** The signed-in user's access token, e.g. from @usefloor/floor's FloorSignIn. */
  token?: () => string | null | undefined | Promise<string | null | undefined>
  fetch?: typeof fetch
  headers?: Record<string, string>
}

export interface CallOptions {
  signal?: AbortSignal
  headers?: Record<string, string>
}

let clientOptions: ClientOptions = {}

/** Sets where the API is and how to get the user's token. */
export function configure(o: ClientOptions): void {
  clientOptions = { ...clientOptions, ...o }
}

/** An answer that wasn't a success: `status` and the backend's `error` message. */
export class ApiError extends Error {
  readonly status: number
  readonly body: unknown
  constructor(status: number, message: string, body: unknown) {
    super(message)
    this.name = 'ApiError'
    this.status = status
    this.body = body
  }
}

type Kind = 'json' | 'text' | 'empty' | 'raw'

async function call<T>(
  method: string,
  path: string,
  kind: Kind,
  o: CallOptions & { body?: unknown; raw?: Blob | ArrayBuffer | string | FormData; query?: object },
): Promise<T> {
  let url = (clientOptions.baseUrl ?? '') + path
  if (o.query) {
    const q = new URLSearchParams()
    for (const [k, v] of Object.entries(o.query)) {
      if (v === undefined || v === null) continue
      for (const one of Array.isArray(v) ? v : [v]) q.append(k, String(one))
    }
    const s = q.toString()
    if (s) url += `?${s}`
  }
  const headers: Record<string, string> = { ...clientOptions.headers, ...o.headers }
  const token = await clientOptions.token?.()
  if (token) headers.authorization = `Bearer ${token}`
  let body: BodyInit | undefined
  if (o.body !== undefined) {
    headers['content-type'] = 'application/json'
    body = JSON.stringify(o.body)
  } else if (o.raw !== undefined) {
    body = o.raw
  }
  const res = await (clientOptions.fetch ?? fetch)(url, { method, headers, body, signal: o.signal })
  if (!res.ok) {
    let data: unknown = null
    let message = res.statusText
    try {
      data = await res.json()
      const e = (data as { error?: unknown } | null)?.error
      if (typeof e === 'string') message = e
    } catch {
      // not JSON
    }
    throw new ApiError(res.status, message, data)
  }
  if (kind === 'raw') return res as unknown as T
  if (kind === 'empty' || res.status === 204) return undefined as T
  if (kind === 'text') return (await res.text()) as T
  return (await res.json()) as T
}
"#;

const REALTIME: &str = r#"/** A realtime channel and the messages it carries. */
export type Channel<T> = string & { readonly __message?: T }
export type MessageOf<C> = C extends Channel<infer T> ? T : never

/** What `listen` needs: @usefloor/floor's `floor.realtime` fits. */
export interface Realtime {
  subscribe(
    channels: string[],
    o: { onMessage: (m: { channel: string; data: unknown }) => void },
  ): { close(): void }
}

/** Calls `onMessage` with each message on `channel`, typed. */
export function listen<T>(realtime: Realtime, channel: Channel<T>, onMessage: (message: T) => void): { close(): void } {
  return realtime.subscribe([channel], {
    onMessage: (m) => {
      if (m.channel === channel) onMessage(m.data as T)
    },
  })
}
"#;

pub fn typescript(app: &App) -> String {
    let mut out = format!(
        "// Generated by the Floor framework from {} {}. Don't edit: rerun `{} --ts <file>`.\n/* eslint-disable */\n\n",
        app.name, app.version, app.name
    );
    out.push_str("// ---- types\n\n");
    for (name, shape) in &app.types.types {
        out.push_str(&ts_declaration(name, shape));
        out.push('\n');
    }
    out.push_str("// ---- the client\n\n");
    out.push_str(RUNTIME);
    out.push('\n');
    let mut root = Node::default();
    for r in &app.routes {
        let (keys, code) = route_fn(r, &app.types);
        let mut node = &mut root;
        for k in keys {
            node = node.children.entry(k).or_default();
        }
        node.methods
            .push((r.method.as_str().to_ascii_lowercase(), code));
    }
    out.push_str("/** The backend's routes: `api.visits.$id.get(id)` is GET /api/visits/{id}. */\nexport const api = {\n");
    emit_node(&mut out, &root, 1);
    out.push_str("}\n\n// ---- realtime\n\n");
    out.push_str(REALTIME);
    out.push_str("\nexport const channels = {\n");
    for c in &app.channels {
        let _ = writeln!(
            out,
            "  {}: {:?} as Channel<{}>,",
            key(c.name),
            format!("app:{}", c.name),
            ts(&c.message)
        );
    }
    out.push_str("} as const\n\n// ---- permissions\n\nexport const permissions = {\n");
    for (p, roles) in app.permissions.entries() {
        let _ = writeln!(out, "  {p:?}: {roles:?},");
    }
    out.push_str(
        "} as const\n\nexport type Permission = keyof typeof permissions\n\n\
         /** Whether a user's roles, or their token's `org_permissions`, allow `permission`, as the backend decides it. */\n\
         export function can(user: { roles?: readonly string[]; org_permissions?: readonly string[] } | null | undefined, permission: Permission): boolean {\n  \
         const allowed: readonly string[] = permissions[permission]\n  \
         return !!user?.roles?.some((r) => allowed.includes(r)) || !!user?.org_permissions?.includes(permission)\n}\n",
    );
    if app
        .permissions
        .entries()
        .any(|(p, _)| app.permissions.is_limited(p))
    {
        out.push_str(
            "\n/** Roles that have a permission only on some records: `own`, or a limit of the backend's. */\n\
             export const permissionLimits: { readonly [P in Permission]?: { readonly [role: string]: readonly string[] } } = {\n",
        );
        for (p, _) in app.permissions.entries() {
            if app.permissions.is_limited(p) {
                let roles: std::collections::BTreeMap<_, _> = app.permissions.limited(p).collect();
                let _ = writeln!(
                    out,
                    "  {p:?}: {},",
                    serde_json::to_string(&roles).unwrap_or_default()
                );
            }
        }
        out.push_str(
            "}\n\n\
             /** On which records a user has `permission`: `'all'`, the limits they have it inside of (`['own']`), or `[]` for none.\n \
             *  `can` is true only for `'all'`. The backend checks each record; this is for what to draw. */\n\
             export function limitOf(user: Parameters<typeof can>[0], permission: Permission): 'all' | readonly string[] {\n  \
             if (can(user, permission)) return 'all'\n  \
             const limits = permissionLimits[permission]\n  \
             return [...new Set(user?.roles?.flatMap((r) => limits?.[r] ?? []) ?? [])]\n}\n",
        );
    }
    out
}

// ---------------------------------------------------------------- OpenAPI

fn schema(shape: &Shape) -> Value {
    match shape {
        Shape::Null => json!({ "type": "null" }),
        Shape::Boolean => json!({ "type": "boolean" }),
        Shape::Integer => json!({ "type": "integer" }),
        Shape::Number => json!({ "type": "number" }),
        Shape::String => json!({ "type": "string" }),
        Shape::Any => json!({}),
        Shape::Literal { value } => json!({ "const": value }),
        Shape::Optional { of } => json!({ "anyOf": [schema(of), { "type": "null" }] }),
        Shape::List { of } => json!({ "type": "array", "items": schema(of) }),
        Shape::Map { of } => json!({ "type": "object", "additionalProperties": schema(of) }),
        Shape::Tuple { of } => {
            json!({ "type": "array", "prefixItems": of.iter().map(schema).collect::<Vec<_>>(), "items": false })
        }
        Shape::Object { fields } => {
            let props: serde_json::Map<String, Value> = fields
                .iter()
                .map(|f| (f.name.clone(), schema(&f.shape)))
                .collect();
            let required: Vec<&str> = fields
                .iter()
                .filter(|f| !f.optional)
                .map(|f| f.name.as_str())
                .collect();
            json!({ "type": "object", "properties": props, "required": required })
        }
        Shape::Union { of } => json!({ "anyOf": of.iter().map(schema).collect::<Vec<_>>() }),
        Shape::Named { name } => json!({ "$ref": format!("#/components/schemas/{name}") }),
    }
}

fn operation_id(r: &Route) -> String {
    let mut id = r.method.as_str().to_ascii_lowercase();
    for seg in r.path.split('/').filter(|s| !s.is_empty() && *s != "api") {
        let seg = seg
            .trim_start_matches('{')
            .trim_end_matches('}')
            .trim_start_matches('*');
        let mut c = seg.chars();
        if let Some(f) = c.next() {
            id.extend(f.to_uppercase());
            id.extend(c.map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }));
        }
    }
    id
}

pub fn openapi(app: &App) -> Value {
    let mut paths = serde_json::Map::new();
    for r in &app.routes {
        let (_, params) = route_keys(r.path);
        let types = param_types(r, &params, &app.types);
        let mut parameters: Vec<Value> = params
            .iter()
            .zip(&types)
            .map(|(p, t)| json!({ "name": p, "in": "path", "required": true, "schema": { "type": if t == "number" { "integer" } else { "string" } } }))
            .collect();
        let mut op = serde_json::Map::new();
        op.insert("operationId".into(), json!(operation_id(r)));
        for i in &r.inputs {
            match i {
                Input::Body { shape } => {
                    op.insert("requestBody".into(), json!({ "required": true, "content": { "application/json": { "schema": schema(shape) } } }));
                }
                Input::Query { shape } => {
                    for f in fields_of(shape, &app.types).unwrap_or(&[]) {
                        parameters.push(json!({ "name": f.name, "in": "query", "required": !f.optional, "schema": schema(&f.shape) }));
                    }
                }
                Input::Bytes => {
                    op.insert(
                        "requestBody".into(),
                        json!({ "content": { "application/octet-stream": {} } }),
                    );
                }
                Input::Form => {
                    op.insert(
                        "requestBody".into(),
                        json!({ "required": true, "content": { "multipart/form-data": {} } }),
                    );
                }
                _ => {}
            }
        }
        op.insert("parameters".into(), Value::Array(parameters));
        let mut responses = serde_json::Map::new();
        match &r.output {
            Output::Json { status, shape } => {
                responses.insert(status.to_string(), json!({ "description": "OK", "content": { "application/json": { "schema": schema(shape) } } }));
            }
            Output::Text => {
                responses.insert("200".into(), json!({ "description": "OK", "content": { "text/plain": { "schema": { "type": "string" } } } }));
            }
            Output::Empty => {
                responses.insert("204".into(), json!({ "description": "No content" }));
            }
            Output::Unknown => {
                responses.insert("default".into(), json!({ "description": "A response" }));
            }
        }
        let error = json!({ "description": "An error", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/Error" } } } });
        responses.insert("4XX".into(), error.clone());
        responses.insert("5XX".into(), error);
        op.insert("responses".into(), Value::Object(responses));
        match r.auth {
            Auth::Public => {
                op.insert("security".into(), json!([]));
            }
            a => {
                op.insert("security".into(), json!([{ "floor": [] }]));
                let who = match a {
                    Auth::SignedIn => json!("signed_in"),
                    Auth::Roles(roles) => json!({ "roles": roles }),
                    Auth::Can(p) => json!({ "can": p }),
                    Auth::Device => json!("device"),
                    Auth::Public => unreachable!(),
                };
                op.insert("x-floor-auth".into(), who);
            }
        }
        let entry = paths.entry(r.path.to_owned()).or_insert_with(|| json!({}));
        entry[r.method.as_str().to_ascii_lowercase()] = Value::Object(op);
    }
    let mut schemas: serde_json::Map<String, Value> = app
        .types
        .types
        .iter()
        .map(|(n, s)| (n.clone(), schema(s)))
        .collect();
    schemas.insert(
        "Error".into(),
        json!({ "type": "object", "properties": { "error": { "type": "string" } }, "required": ["error"] }),
    );
    json!({
        "openapi": "3.1.0",
        "info": { "title": app.name, "version": app.version },
        "paths": paths,
        "components": {
            "schemas": schemas,
            "securitySchemes": { "floor": { "type": "http", "scheme": "bearer", "bearerFormat": "JWT", "description": "A Floor access token for this project" } },
        },
        "x-floor-channels": app.channels.iter().map(|c| json!({ "channel": format!("app:{}", c.name), "message": schema(&c.message) })).collect::<Vec<_>>(),
    })
}

// ---------------------------------------------------------------- zod

fn zod(shape: &Shape) -> String {
    match shape {
        Shape::Null => "z.null()".into(),
        Shape::Boolean => "z.boolean()".into(),
        Shape::Integer => "z.number().int()".into(),
        Shape::Number => "z.number()".into(),
        Shape::String => "z.string()".into(),
        Shape::Any => "z.unknown()".into(),
        Shape::Literal { value } => format!("z.literal({value:?})"),
        Shape::Optional { of } => format!("{}.nullable()", zod(of)),
        Shape::List { of } => format!("z.array({})", zod(of)),
        Shape::Map { of } => format!("z.record(z.string(), {})", zod(of)),
        Shape::Tuple { of } => format!(
            "z.tuple([{}])",
            of.iter().map(zod).collect::<Vec<_>>().join(", ")
        ),
        Shape::Object { fields } => {
            let fs: Vec<String> = fields
                .iter()
                .map(|f| {
                    format!(
                        "{}: {}{}",
                        key(&f.name),
                        zod(&f.shape),
                        if f.optional { ".optional()" } else { "" }
                    )
                })
                .collect();
            format!("z.object({{ {} }})", fs.join(", "))
        }
        Shape::Union { of } if of.is_empty() => "z.never()".into(),
        Shape::Union { of } if of.len() == 1 => zod(&of[0]),
        Shape::Union { of } => format!(
            "z.union([{}])",
            of.iter().map(zod).collect::<Vec<_>>().join(", ")
        ),
        Shape::Named { name } => format!("z.lazy(() => {name}Schema)"),
    }
}

/// zod schemas for the named types; `client` is the path of `floor.gen.ts` without `.ts`.
pub fn zod_schemas(app: &App, client: &str) -> String {
    let mut out = format!(
        "// Generated by the Floor framework from {} {}. Don't edit: rerun `{} --zod <file>`.\n/* eslint-disable */\nimport {{ z }} from 'zod'\nimport type * as T from {client:?}\n\n",
        app.name, app.version, app.name
    );
    for (name, shape) in &app.types.types {
        let _ = writeln!(
            out,
            "export const {name}Schema: z.ZodType<T.{name}> = {}\n",
            zod(shape)
        );
    }
    out
}
