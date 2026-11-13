//! Reading metrics from VictoriaMetrics (PromQL), for the console's charts and for alerts.

use std::collections::BTreeMap;

use floor_core::{Error, Result};
use serde::Deserialize;

use crate::OpsState;

fn base(s: &OpsState) -> Result<&str> {
    s.config
        .victoriametrics_url
        .as_deref()
        .map(|u| u.trim_end_matches('/'))
        .ok_or_else(|| {
            Error::invalid("metrics aren't set up: floord has no observability.victoriametrics_url")
        })
}

/// A Prometheus API call; returns its `data`.
pub async fn call(
    s: &OpsState,
    path: &str,
    params: &[(&str, String)],
) -> Result<serde_json::Value> {
    let url = format!("{}{path}", base(s)?);
    let res = s
        .http
        .post(&url)
        .form(params)
        .send()
        .await
        .map_err(|e| Error::Upstream(format!("VictoriaMetrics: {e}")))?;
    let status = res.status();
    let body: serde_json::Value = res
        .json()
        .await
        .map_err(|e| Error::Upstream(format!("VictoriaMetrics: {e}")))?;
    if body["status"] == "success" {
        return Ok(body["data"].clone());
    }
    let msg = body["error"]
        .as_str()
        .unwrap_or("no error message")
        .to_owned();
    if status.as_u16() == 400 || status.as_u16() == 422 {
        Err(Error::invalid(format!(
            "the query isn't valid PromQL: {msg}"
        )))
    } else {
        Err(Error::Upstream(format!(
            "VictoriaMetrics answered {status}: {msg}"
        )))
    }
}

#[derive(Debug, Deserialize)]
pub struct RangeQuery {
    pub query: String,
    /// Look back this many minutes (default 360).
    pub minutes: Option<i64>,
    /// Seconds between points (default: about 120 points).
    pub step: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct InstantQuery {
    pub query: String,
}

pub async fn range(s: &OpsState, q: &RangeQuery) -> Result<serde_json::Value> {
    let minutes = q.minutes.unwrap_or(360).clamp(5, 30 * 24 * 60);
    let end = time::OffsetDateTime::now_utc().unix_timestamp();
    let start = end - minutes * 60;
    let step = q.step.unwrap_or((minutes * 60 / 120).max(15)).max(15);
    call(
        s,
        "/api/v1/query_range",
        &[
            ("query", q.query.clone()),
            ("start", start.to_string()),
            ("end", end.to_string()),
            ("step", format!("{step}s")),
        ],
    )
    .await
}

pub async fn instant(s: &OpsState, query: &str) -> Result<serde_json::Value> {
    call(s, "/api/v1/query", &[("query", query.to_owned())]).await
}

/// One series of an instant query.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub labels: BTreeMap<String, String>,
    pub value: f64,
}

/// An instant query's vector (a scalar comes back as one unlabelled sample).
pub async fn samples(s: &OpsState, query: &str) -> Result<Vec<Sample>> {
    let data = instant(s, query).await?;
    Ok(parse_samples(&data))
}

pub fn parse_samples(data: &serde_json::Value) -> Vec<Sample> {
    let value_of = |v: &serde_json::Value| -> f64 {
        v.get(1)
            .and_then(|x| x.as_str())
            .and_then(|x| x.parse::<f64>().ok())
            .unwrap_or(f64::NAN)
    };
    match data["resultType"].as_str() {
        Some("vector") => data["result"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|r| Sample {
                        labels: r["metric"]
                            .as_object()
                            .map(|m| {
                                m.iter()
                                    .map(|(k, v)| {
                                        (k.clone(), v.as_str().unwrap_or_default().to_owned())
                                    })
                                    .collect()
                            })
                            .unwrap_or_default(),
                        value: value_of(&r["value"]),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        Some("scalar") => vec![Sample {
            labels: BTreeMap::new(),
            value: value_of(&data["result"]),
        }],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vectors_parse() {
        let data = serde_json::json!({
            "resultType": "vector",
            "result": [{"metric": {"__name__": "x", "device": "GW-1"}, "value": [1, "42.5"]}]
        });
        let s = parse_samples(&data);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].labels["device"], "GW-1");
        assert_eq!(s[0].value, 42.5);
    }
}
