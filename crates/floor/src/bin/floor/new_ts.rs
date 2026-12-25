//! `floor new --ts`: a project of functions in TypeScript (docs/functions.md), and `floor new
//! route|job|mqtt` in one.

use std::path::{Path, PathBuf};

use anyhow::bail;

use crate::dev::{NewJob, NewMqtt, NewRoute, write_new};

/// The `@usefloor/functions` a new project asks for: sdk-functions/package.json's.
const FUNCTIONS: &str = "0.1.1";

const FLOOR_TOML: &str = r#"project = "PROJECT"

# `floor deploy` ships this folder as the project's functions: Floor starts them when a request or
# an event comes, and stops them when they're quiet.
[functions]
memory_mb = 128
"#;

const TSCONFIG: &str = r#"{
  "compilerOptions": {
    "target": "ES2022",
    "module": "ESNext",
    "moduleResolution": "Bundler",
    "types": ["bun"],
    "strict": true,
    "verbatimModuleSyntax": true,
    "skipLibCheck": true,
    "noEmit": true,
    "allowImportingTsExtensions": true
  },
  "include": ["api", "on", "jobs", "test", "*.ts"]
}
"#;

const HEALTH: &str = r#"import { route } from '@usefloor/functions'

export const GET = route({ public: true }, (c) => c.json({ ok: true }))
"#;

const PERMISSIONS: &str = r#"import { permissions } from '@usefloor/functions'

// Which roles may do what, for `route({ can: 'things:read' }, …)` and `cx.can(…)`.
export default permissions({
  'things:read': ['admin'],
})
"#;

const CHANNELS: &str = r#"// Realtime channels and their messages, e.g.
// import { channel } from '@usefloor/functions'
// export const updates = channel<{ id: number }>('updates', { roles: ['admin'] })
export {}
"#;

const TEST: &str = r#"import { expect, test } from 'bun:test'
import { testApp } from '@usefloor/functions/testing'
import { app } from '../.floor/entry'

test('it answers', async () => {
  const t = await testApp(app)
  expect(await (await t.get('/api/health')).json()).toEqual({ ok: true })
})
"#;

/// Whether `root` is a project of functions in TypeScript.
pub fn is_ts(root: &Path) -> bool {
    std::fs::read_to_string(root.join("package.json"))
        .is_ok_and(|s| s.contains("\"@usefloor/functions\""))
}

pub fn project(name: &str, project: &str, floor_path: Option<&Path>) -> anyhow::Result<()> {
    let root = PathBuf::from(name);
    let functions = match floor_path {
        Some(p) => format!("file:{}/sdk-functions", crate::dev::checkout(p)),
        None => format!("^{FUNCTIONS}"),
    };
    let package = serde_json::json!({
        "name": name,
        "private": true,
        "type": "module",
        "scripts": {
            "build": "floor-functions build",
            "typecheck": "floor-functions build && tsc --noEmit",
            "test": "floor-functions build && bun test",
        },
        "dependencies": { "@usefloor/functions": functions, "hono": "^4.6.0" },
        "devDependencies": { "@types/bun": "^1.3.14", "typescript": "~7.0.2" },
    });
    println!("making {name}:");
    let toml = FLOOR_TOML.replace("PROJECT", project);
    let package = serde_json::to_string_pretty(&package)? + "\n";
    for (file, body) in [
        ("package.json", package.as_str()),
        ("floor.toml", &toml),
        ("tsconfig.json", TSCONFIG),
        ("api/health.ts", HEALTH),
        ("permissions.ts", PERMISSIONS),
        ("channels.ts", CHANNELS),
        (
            "db/migrations/0001_init.sql",
            "-- The project's tables.\nselect 1;\n",
        ),
        ("test/app.test.ts", TEST),
        (".gitignore", "node_modules/\ndist/\n.floor/\n"),
    ] {
        write_new(&root.join(file), body)?;
    }
    println!(
        "\nnext:\n  cd {name}\n  bun install        # and commit bun.lock: deploys build from it\n  floor new route things --can things:read\n  floor dev          # runs it here, with real events from Floor\n  bun run test\n  floor deploy"
    );
    Ok(())
}

/// A string in single quotes, as the rest of the project writes them.
fn quoted(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
}

pub fn route(root: &Path, r: &NewRoute, method: &str) -> anyhow::Result<()> {
    let rel = r.path.trim_start_matches('/');
    let rel = rel.trim_start_matches("api/").trim_end_matches(".ts");
    let file = if rel.is_empty() || rel.ends_with('/') {
        root.join("api").join(rel).join("index.ts")
    } else {
        root.join("api").join(format!("{rel}.ts"))
    };
    let access = if r.public {
        "public: true".to_owned()
    } else if let Some(role) = &r.role {
        let roles: Vec<String> = role.split(',').map(|r| quoted(r.trim())).collect();
        match roles.as_slice() {
            [one] => format!("role: {one}"),
            all => format!("roles: [{}]", all.join(", ")),
        }
    } else if let Some(p) = &r.can {
        if !p.contains(':') {
            bail!("--can is resource:action");
        }
        format!("can: {}", quoted(p))
    } else {
        "signedIn: true".to_owned()
    };
    let url = crate::dev::route_url(rel);
    let upper = method.to_uppercase();
    let params: Vec<&str> = rel
        .split('/')
        .filter_map(|s| s.strip_prefix('[').and_then(|s| s.strip_suffix(']')))
        .map(|s| s.trim_start_matches("..."))
        .collect();
    let mut body = String::new();
    let mut answer = vec![format!("todo: {}", quoted(&format!("{upper} {url}")))];
    for p in params {
        let plain = p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !p.starts_with(|c: char| c.is_ascii_digit());
        let key = if plain { p.to_owned() } else { quoted(p) };
        answer.push(format!("{key}: c.req.param({})", quoted(p)));
    }
    if ["post", "put", "patch"].contains(&method) {
        body = "  const input = await c.req.json()\n".into();
        answer.push("input".into());
    }
    let handler = format!(
        "\nexport const {upper} = route({{ {access} }}, async (c) => {{\n{body}  return c.json({{ {} }})\n}})\n",
        answer.join(", ")
    );
    if file.exists() {
        let mut src = std::fs::read_to_string(&file)?;
        if src.contains(&format!("export const {upper} ")) {
            bail!("{} already has {upper}", file.display());
        }
        src.push_str(&handler);
        std::fs::write(&file, src)?;
        println!("added {upper} to {}", file.display());
    } else {
        let head = format!("// {url}\nimport {{ route }} from '@usefloor/functions'\n");
        write_new(&file, &(head + &handler))?;
    }
    if let Some(p) = &r.can {
        let file = root.join("permissions.ts");
        let src = std::fs::read_to_string(&file).unwrap_or_default();
        if src.contains(&quoted(p)) || src.contains(&format!("\"{p}\"")) {
        } else if let Some(new) = with_permission(&src, p) {
            std::fs::write(&file, new)?;
            println!("added {p} for admin to permissions.ts");
        } else {
            println!(
                "permissions.ts doesn't have {p} yet: add `{}: ['admin'],`, or the build fails",
                quoted(p)
            );
        }
    }
    Ok(())
}

/// `permissions.ts` with `p` for admins in it, right after the opening brace. `None` when it
/// isn't written the usual way.
fn with_permission(src: &str, p: &str) -> Option<String> {
    let call = src.find("permissions({").or_else(|| {
        // Its first argument on a line of its own, as formatters put it before a second one.
        let i = src.find("permissions(\n")?;
        src[i + "permissions(".len()..]
            .trim_start()
            .starts_with('{')
            .then_some(i)
    })?;
    let open = call + src[call..].find('{')? + 1;
    let rest = src[open..].strip_prefix('\n')?;
    let indent: String = rest.chars().take_while(|c| *c == ' ').collect();
    let indent = if indent.is_empty() {
        "  ".into()
    } else {
        indent
    };
    let line = format!("\n{indent}{}: ['admin'],", quoted(p));
    Some(format!("{}{line}{}", &src[..open], &src[open..]))
}

pub fn job(root: &Path, j: &NewJob) -> anyhow::Result<()> {
    let body = if let Some(cron) = &j.cron {
        format!(
            "import {{ cron }} from '@usefloor/functions'\n\n// In the project's time zone, or in one of its own: cron(…, {{ timezone: 'Asia/Karachi' }}, …).\nexport default cron({}, async (_run, cx) => {{\n  void cx\n}})\n",
            quoted(cron)
        )
    } else if let Some(q) = &j.queue {
        format!(
            "import {{ job }} from '@usefloor/functions'\n\n// A throw fails the job, and its queue tries it again.\nexport default job<Record<string, unknown>>({{ queue: {}, concurrency: {} }}, async (j, cx) => {{\n  void [j.payload, cx]\n}})\n",
            quoted(q),
            j.concurrency
        )
    } else {
        bail!(
            "functions stop when they're quiet, so they have no --every: use --cron \"*/5 * * * *\""
        );
    };
    write_new(&root.join("jobs").join(format!("{}.ts", j.name)), &body)
}

pub fn mqtt(root: &Path, m: &NewMqtt) -> anyhow::Result<()> {
    let body = format!(
        "import {{ mqtt }} from '@usefloor/functions'\n\n// A message can come twice: `cx.event!.id` stays the same.\nexport default mqtt({}, async (m, cx) => {{\n  void [m.json(), cx]\n}})\n",
        quoted(&m.filter)
    );
    write_new(&root.join("on/mqtt").join(format!("{}.ts", m.name)), &body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_permission_goes_into_the_file() {
        let new = with_permission(PERMISSIONS, "visits:read").unwrap();
        assert!(
            new.contains("permissions({\n  'visits:read': ['admin'],\n  'things:read': ['admin'],"),
            "{new}"
        );
        let two = "export default permissions(\n  {\n    'a:b': ['x'],\n  },\n  { group },\n)\n";
        let new = with_permission(two, "c:d").unwrap();
        assert!(
            new.contains("  {\n    'c:d': ['admin'],\n    'a:b'"),
            "{new}"
        );
        assert_eq!(with_permission("export default rules", "a:b"), None);
        assert_eq!(with_permission("permissions({ 'a:b': [] })", "c:d"), None);
    }

    #[test]
    fn it_asks_for_the_package_in_this_repository() {
        let at = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sdk-functions/package.json");
        // Not there when the crate is built from crates.io.
        let Ok(text) = std::fs::read_to_string(at) else {
            return;
        };
        let package: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(package["version"], FUNCTIONS);
    }
}
