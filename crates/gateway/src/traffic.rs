//! Access logs: every request is logged (target `floor_gateway::access`), counted in metrics,
//! kept among the most recent in memory, and summed per route per minute into
//! `gateway.traffic` (kept 14 days).

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

use floor::api::{GatewayRequest, RouteTraffic, TrafficPoint};
use floor_core::Result;
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

/// How many recent requests are kept for the console and `floor gateway logs`.
const RECENT: usize = 1000;
/// Minutes of traffic kept in `gateway.traffic`.
const KEEP_DAYS: i64 = 14;

#[derive(Debug, Default, Clone, Copy)]
struct Bucket {
    requests: i32,
    client_errors: i32,
    server_errors: i32,
    limited: i32,
    bytes_out: i64,
    total_ms: i64,
    slowest_ms: i32,
}

#[derive(Debug, Default)]
pub struct Traffic {
    recent: Mutex<VecDeque<GatewayRequest>>,
    /// (route, unix minute) → counts not yet written.
    minutes: Mutex<HashMap<(Uuid, i64), Bucket>>,
}

impl Traffic {
    pub(crate) fn record(&self, entry: GatewayRequest, limited: bool) {
        tracing::info!(
            target: "floor_gateway::access",
            host = %entry.hostname,
            method = %entry.method,
            path = %entry.path,
            status = entry.status,
            ms = entry.duration_ms,
            bytes = entry.bytes_out,
            client = %entry.client,
            project = entry.project.as_deref().unwrap_or("-"),
            upstream = entry.upstream.as_deref().unwrap_or("-"),
            request_id = %entry.request_id,
        );
        let class = match entry.status {
            100..=399 => "ok",
            400..=499 => "4xx",
            _ => "5xx",
        };
        // Only routed hostnames become metric labels: an unrouted Host is whatever a client
        // wrote, and a new label per request would grow memory without end.
        let label = if entry.route_id.is_some() {
            entry.hostname.clone()
        } else {
            "unmatched".to_owned()
        };
        metrics::counter!("floor_gateway_requests_total", "host" => label.clone(), "status" => class)
            .increment(1);
        metrics::histogram!("floor_gateway_request_duration_seconds", "host" => label)
            .record(entry.duration_ms as f64 / 1000.0);

        if let Some(route) = entry.route_id {
            let minute = entry.at.unix_timestamp().div_euclid(60);
            let mut minutes = self.minutes.lock().expect("traffic lock");
            let b = minutes.entry((route, minute)).or_default();
            b.requests += 1;
            if (400..500).contains(&entry.status) {
                b.client_errors += 1;
            } else if entry.status >= 500 {
                b.server_errors += 1;
            }
            if limited {
                b.limited += 1;
            }
            b.bytes_out += entry.bytes_out as i64;
            b.total_ms += entry.duration_ms as i64;
            b.slowest_ms = b
                .slowest_ms
                .max(entry.duration_ms.min(i32::MAX as u64) as i32);
        }

        let mut recent = self.recent.lock().expect("traffic lock");
        if recent.len() == RECENT {
            recent.pop_back();
        }
        recent.push_front(entry);
    }

    /// Recent requests, newest first.
    pub fn recent(
        &self,
        host: Option<&str>,
        project: Option<&str>,
        errors_only: bool,
        limit: usize,
    ) -> Vec<GatewayRequest> {
        self.recent
            .lock()
            .expect("traffic lock")
            .iter()
            .filter(|r| host.is_none_or(|h| r.hostname == h))
            .filter(|r| project.is_none_or(|p| r.project.as_deref() == Some(p)))
            .filter(|r| !errors_only || r.status >= 400)
            .take(limit)
            .cloned()
            .collect()
    }

    /// Write finished minutes (or all of them, on shutdown) to `gateway.traffic`.
    pub(crate) async fn flush(&self, db: &PgPool, everything: bool) -> anyhow::Result<()> {
        let current = OffsetDateTime::now_utc().unix_timestamp().div_euclid(60);
        let done: Vec<((Uuid, i64), Bucket)> = {
            let mut minutes = self.minutes.lock().expect("traffic lock");
            let keys: Vec<_> = minutes
                .keys()
                .filter(|(_, m)| everything || *m < current)
                .copied()
                .collect();
            keys.into_iter()
                .filter_map(|k| minutes.remove(&k).map(|b| (k, b)))
                .collect()
        };
        for ((route, minute), b) in done {
            let at = OffsetDateTime::from_unix_timestamp(minute * 60)?;
            // The route may have been deleted meanwhile; its counts go with it.
            sqlx::query(
                "INSERT INTO gateway.traffic
                     (route_id, minute, requests, client_errors, server_errors, limited, bytes_out,
                      total_ms, slowest_ms)
                 SELECT $1, $2, $3, $4, $5, $6, $7, $8, $9
                 WHERE EXISTS (SELECT 1 FROM gateway.routes WHERE id = $1)
                 ON CONFLICT (route_id, minute) DO UPDATE SET
                     requests = gateway.traffic.requests + EXCLUDED.requests,
                     client_errors = gateway.traffic.client_errors + EXCLUDED.client_errors,
                     server_errors = gateway.traffic.server_errors + EXCLUDED.server_errors,
                     limited = gateway.traffic.limited + EXCLUDED.limited,
                     bytes_out = gateway.traffic.bytes_out + EXCLUDED.bytes_out,
                     total_ms = gateway.traffic.total_ms + EXCLUDED.total_ms,
                     slowest_ms = greatest(gateway.traffic.slowest_ms, EXCLUDED.slowest_ms)",
            )
            .bind(route)
            .bind(at)
            .bind(b.requests)
            .bind(b.client_errors)
            .bind(b.server_errors)
            .bind(b.limited)
            .bind(b.bytes_out)
            .bind(b.total_ms)
            .bind(b.slowest_ms)
            .execute(db)
            .await?;
        }
        Ok(())
    }
}

pub(crate) async fn prune(db: &PgPool) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM gateway.traffic WHERE minute < now() - make_interval(days => $1)")
        .bind(KEEP_DAYS as i32)
        .execute(db)
        .await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
struct PointRow {
    route_id: Uuid,
    hostname: String,
    path_prefix: String,
    project: Option<String>,
    at: OffsetDateTime,
    requests: i64,
    client_errors: i64,
    server_errors: i64,
    limited: i64,
    bytes_out: i64,
    total_ms: i64,
    slowest_ms: i64,
}

/// Traffic per route over the last `hours`, in buckets of `bucket_minutes`.
pub async fn series(
    db: &PgPool,
    hours: i64,
    bucket_minutes: i64,
    project: Option<&str>,
) -> Result<Vec<RouteTraffic>> {
    let rows: Vec<PointRow> = sqlx::query_as(
        "SELECT r.id AS route_id, r.hostname, r.path_prefix, p.slug AS project,
                date_bin(make_interval(mins => $2), t.minute, TIMESTAMPTZ '2000-01-01') AS at,
                sum(t.requests)::bigint AS requests,
                sum(t.client_errors)::bigint AS client_errors,
                sum(t.server_errors)::bigint AS server_errors,
                sum(t.limited)::bigint AS limited,
                sum(t.bytes_out)::bigint AS bytes_out,
                sum(t.total_ms)::bigint AS total_ms,
                max(t.slowest_ms)::bigint AS slowest_ms
           FROM gateway.traffic t
           JOIN gateway.routes r ON r.id = t.route_id
           LEFT JOIN core.projects p ON p.id = r.project_id
          WHERE t.minute >= now() - make_interval(hours => $1)
            AND ($3::text IS NULL OR p.slug = $3)
          GROUP BY 1, 2, 3, 4, 5
          ORDER BY r.hostname, r.path_prefix, at",
    )
    .bind(hours as i32)
    .bind(bucket_minutes as i32)
    .bind(project)
    .fetch_all(db)
    .await?;
    let mut out: Vec<RouteTraffic> = Vec::new();
    for r in rows {
        let point = TrafficPoint {
            at: r.at,
            requests: r.requests,
            client_errors: r.client_errors,
            server_errors: r.server_errors,
            limited: r.limited,
            bytes_out: r.bytes_out,
            avg_ms: if r.requests > 0 {
                r.total_ms / r.requests
            } else {
                0
            },
            slowest_ms: r.slowest_ms,
        };
        match out.last_mut() {
            Some(last) if last.route_id == r.route_id => last.points.push(point),
            _ => out.push(RouteTraffic {
                route_id: r.route_id,
                hostname: r.hostname,
                path_prefix: r.path_prefix,
                project: r.project,
                points: vec![point],
            }),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(status: u16, route: Option<Uuid>) -> GatewayRequest {
        GatewayRequest {
            at: OffsetDateTime::from_unix_timestamp(600).unwrap(),
            hostname: "a.example.com".into(),
            method: "GET".into(),
            path: "/".into(),
            status,
            duration_ms: 12,
            bytes_out: 100,
            client: "10.0.0.1".into(),
            project: Some("sl".into()),
            route_id: route,
            upstream: None,
            request_id: "r".into(),
        }
    }

    #[test]
    fn counts_per_route_minute_and_keeps_recent() {
        let t = Traffic::default();
        let route = Uuid::now_v7();
        t.record(entry(200, Some(route)), false);
        t.record(entry(429, Some(route)), true);
        t.record(entry(502, Some(route)), false);
        t.record(entry(404, None), false);
        let b = t.minutes.lock().unwrap()[&(route, 10)];
        assert_eq!(
            (b.requests, b.client_errors, b.server_errors, b.limited),
            (4 - 1, 1, 1, 1)
        );
        assert_eq!(t.recent(None, None, false, 10).len(), 4);
        assert_eq!(t.recent(None, None, true, 10).len(), 3);
        assert_eq!(t.recent(None, None, false, 10)[0].status, 404);
    }
}
