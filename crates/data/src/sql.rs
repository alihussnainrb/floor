//! DDL can't take bind parameters, so roles, databases and passwords are spliced into SQL here.
//! Every name comes from a validated project slug and every password from [`password`]
//! (base64url only), and both are quoted anyway.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use floor_core::Result;
use sqlx::{AssertSqlSafe, PgExecutor};

pub fn ident(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

pub fn literal(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// 32 random bytes, base64url: safe in SQL literals, URLs and Valkey ACL rules.
pub fn password() -> anyhow::Result<String> {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).map_err(|e| anyhow::anyhow!("os rng: {e}"))?;
    Ok(URL_SAFE_NO_PAD.encode(b))
}

/// Run one statement over the simple protocol (`CREATE DATABASE` refuses transactions).
pub async fn exec<'c>(e: impl PgExecutor<'c>, sql: String) -> Result<()> {
    sqlx::raw_sql(AssertSqlSafe(sql)).execute(e).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting() {
        assert_eq!(ident("sl"), "\"sl\"");
        assert_eq!(ident("a\"b"), "\"a\"\"b\"");
        assert_eq!(literal("it's"), "'it''s'");
        let p = password().unwrap();
        assert_eq!(p.len(), 43);
        assert!(
            p.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
    }
}
