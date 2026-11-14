//! Topic names and filters (MQTT 3.1.1 §4.7), and the access rules a token grants.

/// Whether `name` is a valid topic name to publish to: not empty, no wildcards, no NUL.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 65_535 && !name.contains(['+', '#', '\0'])
}

/// Whether `filter` is a valid subscription filter: `#` only last and alone in its level, `+`
/// alone in its level.
pub fn valid_filter(filter: &str) -> bool {
    if filter.is_empty() || filter.len() > 65_535 || filter.contains('\0') {
        return false;
    }
    let levels: Vec<&str> = filter.split('/').collect();
    for (i, l) in levels.iter().enumerate() {
        if l.contains('#') && (*l != "#" || i + 1 != levels.len()) {
            return false;
        }
        if l.contains('+') && *l != "+" {
            return false;
        }
    }
    true
}

/// Whether topic `name` matches `filter`. Topics starting with `$` (`$SYS/…`) are not matched
/// by a filter starting with a wildcard (§4.7.2).
pub fn matches(filter: &str, name: &str) -> bool {
    if name.starts_with('$') && (filter.starts_with('+') || filter.starts_with('#')) {
        return false;
    }
    let mut f = filter.split('/');
    let mut n = name.split('/');
    loop {
        match (f.next(), n.next()) {
            (Some("#"), _) => return true,
            (Some("+"), Some(_)) => {}
            (Some(a), Some(b)) if a == b => {}
            (None, None) => return true,
            _ => return false,
        }
    }
}

/// Whether every topic `inner` can match is one `outer` matches too: a subscription to `inner`
/// stays within what `outer` allows.
pub fn covers(outer: &str, inner: &str) -> bool {
    let mut o = outer.split('/');
    let mut i = inner.split('/');
    loop {
        match (o.next(), i.next()) {
            (Some("#"), _) => return true,
            // `+` in the allowed filter covers any one level, a `+` asked for included.
            (Some("+"), Some(x)) if x != "#" => {}
            (Some(a), Some(b)) if a == b => {}
            (None, None) => return true,
            _ => return false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Publish,
    Subscribe,
}

/// One rule from a token's `acl` claim, in EMQX's JWT ACL format:
/// `{"permission": "allow"|"deny", "action": "publish"|"subscribe"|"all", "topic": "<filter>"}`,
/// optionally with `"retain": true|false` and `"qos": [0, 1]` (publishes only). A topic written
/// `eq <topic>` is taken literally (its `+` and `#` aren't wildcards).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Rule {
    pub allow: bool,
    pub publish: bool,
    pub subscribe: bool,
    pub topic: String,
    /// The topic is literal (`eq …`).
    pub exact: bool,
    /// Only publishes with this retain flag.
    pub retain: Option<bool>,
    /// Only these QoS levels.
    pub qos: Option<Vec<u8>>,
}

impl Rule {
    pub fn from_json(v: &serde_json::Value) -> Option<Rule> {
        let allow = match v["permission"].as_str()? {
            "allow" => true,
            "deny" => false,
            _ => return None,
        };
        let (publish, subscribe) = match v["action"].as_str()? {
            "publish" => (true, false),
            "subscribe" => (false, true),
            "all" | "pubsub" => (true, true),
            _ => return None,
        };
        let raw = v["topic"].as_str()?;
        let (topic, exact) = match raw.strip_prefix("eq ") {
            Some(t) => (t.to_owned(), true),
            None => (raw.to_owned(), false),
        };
        if topic.is_empty() || (!exact && !valid_filter(&topic)) {
            return None;
        }
        let level = |x: &serde_json::Value| x.as_u64().filter(|q| *q <= 2).map(|q| q as u8);
        // A qualifier that can't be read makes the rule unreadable (not one without it).
        let qos = match v.get("qos") {
            None | Some(serde_json::Value::Null) => None,
            Some(serde_json::Value::Array(a)) => {
                Some(a.iter().map(level).collect::<Option<Vec<u8>>>()?)
            }
            Some(q) => Some(vec![level(q)?]),
        };
        let retain = match v.get("retain") {
            None | Some(serde_json::Value::Null) => None,
            Some(r) => Some(r.as_bool()?),
        };
        Some(Rule {
            allow,
            publish,
            subscribe,
            topic,
            exact,
            retain,
            qos,
        })
    }

    fn applies(&self, action: Action) -> bool {
        match action {
            Action::Publish => self.publish,
            Action::Subscribe => self.subscribe,
        }
    }
}

/// A publish or subscription, as the rules see it.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    pub action: Action,
    pub topic: &'a str,
    pub qos: u8,
    /// Publishes only.
    pub retain: bool,
}

/// The first rule that applies decides; nothing applies: denied.
pub fn permits(rules: &[Rule], req: Request<'_>) -> bool {
    for r in rules {
        if !r.applies(req.action) {
            continue;
        }
        if req.action == Action::Publish && r.retain.is_some_and(|want| want != req.retain) {
            continue;
        }
        if r.qos.as_ref().is_some_and(|q| !q.contains(&req.qos)) {
            continue;
        }
        let hit = if r.exact {
            r.topic == req.topic
        } else {
            match req.action {
                Action::Publish => matches(&r.topic, req.topic),
                Action::Subscribe => covers(&r.topic, req.topic),
            }
        };
        if hit {
            return r.allow;
        }
    }
    false
}

/// [`permits`], for a QoS 0, unretained request.
pub fn allowed(rules: &[Rule], action: Action, topic: &str) -> bool {
    permits(
        rules,
        Request {
            action,
            topic,
            qos: 0,
            retain: false,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_and_names() {
        for ok in ["a/b", "a/+/c", "a/#", "#", "+", "+/+", "sl/GW-1/#"] {
            assert!(valid_filter(ok), "{ok}");
        }
        for bad in ["", "a/#/b", "a#", "a/b+", "a/+b/c"] {
            assert!(!valid_filter(bad), "{bad}");
        }
        assert!(valid_name("sl/GW-1/health"));
        assert!(!valid_name("sl/+/health"));
        assert!(!valid_name(""));
    }

    #[test]
    fn matching() {
        assert!(matches("sl/+/health", "sl/GW-1/health"));
        assert!(matches("sl/#", "sl/GW-1/health"));
        assert!(matches("sl/#", "sl"));
        assert!(matches("#", "a/b"));
        assert!(!matches("sl/+", "sl/a/b"));
        assert!(!matches("#", "$SYS/x"));
        assert!(!matches("+/x", "$SYS/x"));
        assert!(matches("$SYS/#", "$SYS/x"));
        assert!(matches("a//b", "a//b"));
    }

    #[test]
    fn device_rules_confine_it_to_its_own_topics() {
        let rules = vec![
            Rule::from_json(&serde_json::json!(
                {"permission": "allow", "action": "all", "topic": "sl/GW-1/#"}
            ))
            .unwrap(),
        ];
        assert!(allowed(&rules, Action::Publish, "sl/GW-1/health"));
        assert!(allowed(&rules, Action::Subscribe, "sl/GW-1/config"));
        assert!(allowed(&rules, Action::Subscribe, "sl/GW-1/#"));
        assert!(allowed(&rules, Action::Subscribe, "sl/GW-1/+"));
        // Not another device's, nor a wildcard reaching past its own.
        assert!(!allowed(&rules, Action::Publish, "sl/GW-2/health"));
        assert!(!allowed(&rules, Action::Subscribe, "sl/+/health"));
        assert!(!allowed(&rules, Action::Subscribe, "sl/#"));
        assert!(!allowed(&rules, Action::Subscribe, "#"));
        assert!(!allowed(&[], Action::Publish, "sl/GW-1/health"));
    }

    #[test]
    fn emqx_rule_forms() {
        let rules: Vec<Rule> = [
            serde_json::json!({"permission": "allow", "action": "publish", "topic": "eq sl/GW-1/status", "retain": true}),
            serde_json::json!({"permission": "allow", "action": "subscribe", "topic": "eq sl/GW-1/#"}),
            serde_json::json!({"permission": "allow", "action": "publish", "topic": "sl/GW-1/+", "qos": [0, 1]}),
            serde_json::json!({"permission": "deny", "action": "all", "topic": "#"}),
        ]
        .iter()
        .map(|v| Rule::from_json(v).unwrap())
        .collect();
        let publish = |topic, qos, retain| {
            permits(
                &rules,
                Request {
                    action: Action::Publish,
                    topic,
                    qos,
                    retain,
                },
            )
        };
        // The retained status rule, or the general one for an unretained status.
        assert!(publish("sl/GW-1/status", 1, true));
        assert!(publish("sl/GW-1/status", 1, false));
        assert!(!publish("sl/GW-1/health", 2, false));
        assert!(!publish("sl/GW-2/health", 0, false));
        // `eq`: the literal filter only, not what it would match.
        assert!(allowed(&rules, Action::Subscribe, "sl/GW-1/#"));
        assert!(!allowed(&rules, Action::Subscribe, "sl/GW-1/config"));
    }

    #[test]
    fn first_rule_decides() {
        let rules = vec![
            Rule::from_json(&serde_json::json!({"permission": "deny", "action": "publish", "topic": "sl/GW-1/config"})).unwrap(),
            Rule::from_json(&serde_json::json!({"permission": "allow", "action": "all", "topic": "sl/GW-1/#"})).unwrap(),
        ];
        assert!(!allowed(&rules, Action::Publish, "sl/GW-1/config"));
        assert!(allowed(&rules, Action::Subscribe, "sl/GW-1/config"));
    }
}
