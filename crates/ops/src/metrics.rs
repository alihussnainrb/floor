//! PromQL over floord's own samples (see `tsdb`), answered in the Prometheus API's shape, for the
//! console's charts, alerts and MCP.

use std::collections::BTreeMap;

use floor_core::{Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::OpsState;
use crate::promql::{self, Eval, Labels};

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

fn parse(query: &str) -> Result<promql::Expr> {
    promql::parse(query).map_err(|e| Error::invalid(format!("the query isn't valid PromQL: {e}")))
}

fn eval_err(e: promql::EvalError) -> Error {
    Error::invalid(format!("the query can't be answered: {}", e.0))
}

fn metric(l: &Labels) -> Value {
    Value::Object(
        l.iter()
            .map(|(k, v)| (k.clone(), v.clone().into()))
            .collect(),
    )
}

/// Evaluate at each of `times`.
async fn evaluate(
    s: &OpsState,
    expr: &promql::Expr,
    times: &[f64],
) -> Result<Vec<(f64, promql::Value)>> {
    let selectors = expr.selectors();
    let series = s.tsdb.fetch(&selectors, times, expr.window()).await?;
    times
        .iter()
        .map(|&t| {
            Eval { series: &series, t }
                .eval(expr)
                .map(|v| (t, v))
                .map_err(eval_err)
        })
        .collect()
}

pub async fn range(s: &OpsState, q: &RangeQuery) -> Result<Value> {
    let expr = parse(&q.query)?;
    let max_minutes = i64::from(s.tsdb.retention_days()) * 24 * 60;
    let minutes = q.minutes.unwrap_or(360).clamp(5, max_minutes);
    let step = q.step.unwrap_or((minutes * 60 / 120).max(30)).max(15) as f64;
    let end = crate::tsdb::now();
    let start = end - (minutes * 60) as f64;
    let n = ((end - start) / step) as usize;
    if n > 2_000 {
        return Err(Error::invalid(
            "that's more than 2,000 points: ask for a longer step",
        ));
    }
    let times: Vec<f64> = (0..=n).map(|i| start + i as f64 * step).collect();
    let mut series: BTreeMap<Labels, Vec<Value>> = BTreeMap::new();
    for (t, v) in evaluate(s, &expr, &times).await? {
        match v {
            promql::Value::Scalar(x) => series
                .entry(Labels::new())
                .or_default()
                .push(json!([t, promql::format_value(x)])),
            promql::Value::Vector(v) => {
                for sample in v {
                    series
                        .entry(sample.labels)
                        .or_default()
                        .push(json!([t, promql::format_value(sample.value)]));
                }
            }
        }
    }
    Ok(json!({
        "resultType": "matrix",
        "result": series
            .into_iter()
            .map(|(l, values)| json!({ "metric": metric(&l), "values": values }))
            .collect::<Vec<_>>(),
    }))
}

pub async fn instant(s: &OpsState, query: &str) -> Result<Value> {
    let expr = parse(query)?;
    let t = crate::tsdb::now();
    let (_, v) = evaluate(s, &expr, &[t])
        .await?
        .pop()
        .ok_or_else(|| Error::invalid("nothing to evaluate"))?;
    Ok(match v {
        promql::Value::Scalar(x) => json!({
            "resultType": "scalar",
            "result": [t, promql::format_value(x)],
        }),
        promql::Value::Vector(v) => json!({
            "resultType": "vector",
            "result": v
                .iter()
                .map(|s| json!({ "metric": metric(&s.labels), "value": [t, promql::format_value(s.value)] }))
                .collect::<Vec<_>>(),
        }),
    })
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

pub fn parse_samples(data: &Value) -> Vec<Sample> {
    let value_of = |v: &Value| -> f64 {
        v.get(1)
            .and_then(|x| x.as_str())
            .and_then(|x| match x {
                "NaN" => Some(f64::NAN),
                "+Inf" => Some(f64::INFINITY),
                "-Inf" => Some(f64::NEG_INFINITY),
                x => x.parse::<f64>().ok(),
            })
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
