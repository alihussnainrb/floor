//! Subscriptions by topic level, so routing a message looks only at filters that can match.

use std::collections::HashMap;

#[cfg(test)]
use crate::topic;

/// A subscriber's id (its client id) and the QoS it was granted.
pub type Subs = HashMap<String, u8>;

#[derive(Default, Debug)]
pub struct Trie {
    root: Node,
    len: usize,
}

#[derive(Default, Debug)]
struct Node {
    children: HashMap<String, Node>,
    /// `+` at this level.
    plus: Option<Box<Node>>,
    /// `#` at this level: everything below (and this level itself).
    hash: Subs,
    /// A filter ending exactly here.
    here: Subs,
}

impl Node {
    fn is_empty(&self) -> bool {
        self.children.is_empty()
            && self.plus.is_none()
            && self.hash.is_empty()
            && self.here.is_empty()
    }
}

impl Trie {
    /// Add (or change the QoS of) `client`'s subscription to `filter`. Returns whether it's new.
    pub fn insert(&mut self, filter: &str, client: &str, qos: u8) -> bool {
        let mut node = &mut self.root;
        let levels: Vec<&str> = filter.split('/').collect();
        for (i, level) in levels.iter().enumerate() {
            match *level {
                "#" => {
                    debug_assert!(i + 1 == levels.len());
                    let new = node.hash.insert(client.to_owned(), qos).is_none();
                    self.len += usize::from(new);
                    return new;
                }
                "+" => node = node.plus.get_or_insert_with(Box::default),
                l => node = node.children.entry(l.to_owned()).or_default(),
            }
        }
        let new = node.here.insert(client.to_owned(), qos).is_none();
        self.len += usize::from(new);
        new
    }

    /// Remove `client`'s subscription to `filter`. Returns whether there was one.
    pub fn remove(&mut self, filter: &str, client: &str) -> bool {
        fn go(node: &mut Node, levels: &[&str], client: &str) -> bool {
            let Some((first, rest)) = levels.split_first() else {
                return node.here.remove(client).is_some();
            };
            match *first {
                "#" => node.hash.remove(client).is_some(),
                "+" => {
                    let Some(p) = node.plus.as_mut() else {
                        return false;
                    };
                    let removed = go(p, rest, client);
                    if p.is_empty() {
                        node.plus = None;
                    }
                    removed
                }
                l => {
                    let Some(c) = node.children.get_mut(l) else {
                        return false;
                    };
                    let removed = go(c, rest, client);
                    if c.is_empty() {
                        node.children.remove(l);
                    }
                    removed
                }
            }
        }
        let levels: Vec<&str> = filter.split('/').collect();
        let removed = go(&mut self.root, &levels, client);
        self.len -= usize::from(removed);
        removed
    }

    /// Every subscriber whose filter matches `name`, with the highest QoS it was granted.
    pub fn matching(&self, name: &str) -> Subs {
        fn add(out: &mut Subs, subs: &Subs) {
            for (c, q) in subs {
                let e = out.entry(c.clone()).or_insert(*q);
                *e = (*e).max(*q);
            }
        }
        fn go(node: &Node, levels: &[&str], out: &mut Subs, top: bool) {
            // `$SYS/…` isn't matched by a wildcard in the first level.
            let dollar = top && levels.first().is_some_and(|l| l.starts_with('$'));
            if !dollar {
                add(out, &node.hash);
            }
            let Some((first, rest)) = levels.split_first() else {
                add(out, &node.here);
                return;
            };
            if let Some(c) = node.children.get(*first) {
                go(c, rest, out, false);
            }
            if !dollar && let Some(p) = &node.plus {
                go(p, rest, out, false);
            }
        }
        let levels: Vec<&str> = name.split('/').collect();
        let mut out = Subs::new();
        go(&self.root, &levels, &mut out, true);
        out
    }

    pub fn len(&self) -> usize {
        self.len
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// The same answer as the trie, the slow way (for tests).
#[cfg(test)]
fn brute(subs: &[(&str, &str, u8)], name: &str) -> Subs {
    let mut out = Subs::new();
    for (f, c, q) in subs {
        if topic::matches(f, name) {
            let e = out.entry((*c).to_owned()).or_insert(*q);
            *e = (*e).max(*q);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_like_the_spec() {
        let subs = [
            ("sl/GW-1/#", "a", 1),
            ("sl/+/health", "b", 0),
            ("#", "c", 0),
            ("sl/GW-1/config", "d", 1),
            ("sl/GW-1", "e", 0),
            ("$SYS/#", "f", 0),
            ("+/GW-1/config", "a", 0),
            ("sl/#", "g", 1),
        ];
        let mut t = Trie::default();
        for (f, c, q) in subs {
            assert!(topic::valid_filter(f));
            t.insert(f, c, q);
        }
        for name in [
            "sl/GW-1/health",
            "sl/GW-1/config",
            "sl/GW-1",
            "sl",
            "sl/GW-2/health",
            "$SYS/brokers",
            "other/x",
            "sl/GW-1/a/b",
        ] {
            assert_eq!(t.matching(name), brute(&subs, name), "{name}");
        }
        assert_eq!(t.len(), subs.len());
        assert!(t.remove("sl/+/health", "b"));
        assert!(!t.remove("sl/+/health", "b"));
        assert!(!t.matching("sl/GW-2/health").contains_key("b"));
        for (f, c, _) in subs {
            t.remove(f, c);
        }
        assert!(t.is_empty());
        assert!(t.root.is_empty());
    }
}
