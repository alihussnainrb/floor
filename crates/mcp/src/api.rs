//! The endpoints of Floor's API a person's token reaches, for `list_api`: what `call_api` can
//! call. `api.txt` has one per line, and a test holds it to the routes in the code.

const ENDPOINTS: &str = include_str!("api.txt");

/// The endpoints whose line has every word of `query` (all of them without one).
pub fn find(query: &str) -> String {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let found: Vec<&str> = ENDPOINTS
        .lines()
        .filter(|l| {
            let l = l.to_lowercase();
            words.iter().all(|w| l.contains(w.as_str()))
        })
        .collect();
    if found.is_empty() {
        return format!(
            "No endpoint has all of {query:?}. Try one word, e.g. \"cron\", or leave the query out."
        );
    }
    found.join("\n")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use super::*;

    /// Left out on purpose: streams, uploads of files, and what only a project's own workers or
    /// CI call.
    const NOT_LISTED: &[&str] = &[
        "GET /v1/projects/{slug}/realtime/ws",
        "GET /v1/projects/{slug}/realtime/sse",
        "PUT /v1/projects/{slug}/deployments/{id}/site",
        "POST /v1/projects/{slug}/deployments",
        "POST /v1/projects/{slug}/bundles",
        "POST /v1/projects/{slug}/queues/{queue}/claim",
        "POST /v1/projects/{slug}/jobs/{id}/complete",
        "POST /v1/projects/{slug}/jobs/{id}/extend",
        "POST /v1/projects/{slug}/jobs/{id}/fail",
    ];

    /// Every `.route("/projects…", get(…).post(…))` in a source file.
    fn routes(source: &str, out: &mut BTreeSet<String>) {
        for part in source.split(".route(").skip(1) {
            let Some(path) = part.trim_start().strip_prefix('"') else {
                continue;
            };
            let Some((path, rest)) = path.split_once('"') else {
                continue;
            };
            if path != "/projects" && !path.starts_with("/projects/") {
                continue;
            }
            // Up to the parenthesis that closes `.route(`.
            let mut depth = 1;
            let end = rest
                .find(|c| {
                    match c {
                        '(' => depth += 1,
                        ')' => depth -= 1,
                        _ => {}
                    }
                    depth == 0
                })
                .unwrap_or(rest.len());
            for method in ["get", "post", "put", "patch", "delete"] {
                let called = rest[..end]
                    .match_indices(&format!("{method}("))
                    .any(|(i, _)| !rest[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_'));
                if called {
                    out.insert(format!("{} /v1{path}", method.to_uppercase()));
                }
            }
        }
    }

    fn walk(dir: &Path, out: &mut BTreeSet<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let source = std::fs::read_to_string(&path).unwrap();
                let code = source.split("#[cfg(test)]\nmod tests").next().unwrap();
                routes(code, out);
            }
        }
    }

    #[test]
    fn every_project_endpoint_is_listed_and_none_that_is_gone() {
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let mut code = BTreeSet::new();
        for entry in std::fs::read_dir(crates).unwrap() {
            let src = entry.unwrap().path().join("src");
            if src.is_dir() {
                walk(&src, &mut code);
            }
        }
        assert!(code.len() > 200, "found only {} routes", code.len());
        for left_out in NOT_LISTED {
            assert!(code.remove(*left_out), "{left_out} is gone: drop it here");
        }
        let listed: BTreeSet<String> = ENDPOINTS
            .lines()
            .map(|l| l.split("  ").next().unwrap().to_owned())
            .filter(|l| l.contains(" /v1/projects"))
            .collect();
        let missing: Vec<_> = code.difference(&listed).collect();
        let gone: Vec<_> = listed.difference(&code).collect();
        assert!(
            missing.is_empty(),
            "add to crates/mcp/src/api.txt: {missing:#?}"
        );
        assert!(gone.is_empty(), "no such route any more: {gone:#?}");
    }

    #[test]
    fn words_narrow_the_list() {
        let cron = find("cron run");
        assert_eq!(cron, "POST /v1/projects/{slug}/cron/{name}/run  run it now");
        assert!(find("").lines().count() > 200);
        assert!(find("nosuchthing").starts_with("No endpoint"));
    }
}
