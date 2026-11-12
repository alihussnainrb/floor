//! MQTT topic filters, shared by the realtime hub and telemetry ingest.

/// `+` matches one level, `#` (last) any number of levels including none.
pub fn topic_matches(filter: &str, topic: &str) -> bool {
    let mut f = filter.split('/');
    let mut t = topic.split('/');
    loop {
        match (f.next(), t.next()) {
            (Some("#"), _) => return true,
            (Some("+"), Some(_)) => {}
            (Some(a), Some(b)) if a == b => {}
            (None, None) => return true,
            _ => return false,
        }
    }
}

/// A well-formed filter: `#` only last, wildcards only as whole levels, no empty levels.
pub fn valid_filter(f: &str) -> bool {
    let levels: Vec<&str> = f.split('/').collect();
    levels.iter().enumerate().all(|(i, l)| match *l {
        "#" => i == levels.len() - 1,
        "+" => true,
        l => !l.is_empty() && !l.contains(['+', '#']),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters() {
        assert!(topic_matches("sl/+/telemetry", "sl/SL-GW-0142/telemetry"));
        assert!(!topic_matches("sl/+/telemetry", "sl/SL-GW-0142/health"));
        assert!(topic_matches("sl/#", "sl/SL-GW-0142/app/lamp/3"));
        assert!(topic_matches("sl/SL-GW-0142/#", "sl/SL-GW-0142"));
        assert!(!topic_matches("sl/+", "sl/a/b"));
        assert!(valid_filter("sl/+/telemetry"));
        assert!(!valid_filter("sl/#/x"));
        assert!(!valid_filter("sl//x"));
        assert!(!valid_filter("sl/a+"));
    }
}
