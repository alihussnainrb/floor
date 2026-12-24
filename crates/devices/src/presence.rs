//! Device presence and health, fed by floord's MQTT bridge.
//!
//! floord's broker reports every client connect and disconnect; devices sign in as
//! `<project>:<hardware_id>`, so each event maps to one device. The bridge also reconciles against
//! the broker's list of connected
//! clients at startup and every minute, so a missed event (floord restarting, say) heals itself.
//! Every change between online and offline is kept for 30 days for the connection history.

use std::collections::{HashMap, HashSet};

use floor::api::{ConnectionHistory, ConnectionSegment, FleetOnline, FleetOnlinePoint};
use floor_core::{Error, Result};
use sqlx::PgPool;
use sqlx::types::Json;
use time::OffsetDateTime;
use uuid::Uuid;

const KEEP_DAYS: i32 = 30;

/// A device went online or offline.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub device_id: Uuid,
    pub project: String,
    pub hardware_id: String,
    pub online: bool,
    pub at: OffsetDateTime,
    pub reason: Option<String>,
}

/// `sl:SL-GW-0142` → (`sl`, `SL-GW-0142`); other usernames aren't devices.
pub fn parse_username(username: &str) -> Option<(&str, &str)> {
    let (project, hw) = username.split_once(':')?;
    (!project.is_empty() && !hw.is_empty()).then_some((project, hw))
}

async fn record(db: &PgPool, c: &Change) -> Result<()> {
    sqlx::query(
        "INSERT INTO devices.presence_events (device_id, at, online, reason) VALUES ($1, $2, $3, $4)",
    )
    .bind(c.device_id)
    .bind(c.at)
    .bind(c.online)
    .bind(c.reason.as_deref())
    .execute(db)
    .await?;
    Ok(())
}

/// A client signed in. Returns the change if the device wasn't already online.
pub async fn connected(
    db: &PgPool,
    username: &str,
    at: OffsetDateTime,
    ip: Option<&str>,
) -> Result<Option<Change>> {
    let Some((project, hw)) = parse_username(username) else {
        return Ok(None);
    };
    let row: Option<(Uuid, bool)> = sqlx::query_as(
        "UPDATE devices.devices d SET online = true, connected_at = $3,
                last_seen_at = greatest(d.last_seen_at, $3), client_ip = $4
         FROM core.projects p, devices.devices old
         WHERE p.id = d.project_id AND old.id = d.id AND p.slug = $1 AND d.hardware_id = $2
         RETURNING d.id, old.online",
    )
    .bind(project)
    .bind(hw)
    .bind(at)
    .bind(ip)
    .fetch_optional(db)
    .await?;
    let Some((device_id, was_online)) = row else {
        return Ok(None);
    };
    if was_online {
        return Ok(None);
    }
    let c = Change {
        device_id,
        project: project.to_owned(),
        hardware_id: hw.to_owned(),
        online: true,
        at,
        reason: None,
    };
    record(db, &c).await?;
    Ok(Some(c))
}

/// A client went away. Ignored when it is older than the device's current connection (the broker
/// can report a replaced session's disconnect after the new connect).
pub async fn disconnected(
    db: &PgPool,
    username: &str,
    at: OffsetDateTime,
    reason: Option<&str>,
) -> Result<Option<Change>> {
    let Some((project, hw)) = parse_username(username) else {
        return Ok(None);
    };
    if matches!(reason, Some("takenover" | "discarded")) {
        return Ok(None);
    }
    let row: Option<Uuid> = sqlx::query_scalar(
        "UPDATE devices.devices d SET online = false
         FROM core.projects p
         WHERE p.id = d.project_id AND p.slug = $1 AND d.hardware_id = $2 AND d.online
           AND (d.connected_at IS NULL OR d.connected_at <= $3)
         RETURNING d.id",
    )
    .bind(project)
    .bind(hw)
    .bind(at)
    .fetch_optional(db)
    .await?;
    let Some(device_id) = row else {
        return Ok(None);
    };
    let c = Change {
        device_id,
        project: project.to_owned(),
        hardware_id: hw.to_owned(),
        online: false,
        at,
        reason: reason.map(str::to_owned),
    };
    record(db, &c).await?;
    Ok(Some(c))
}

/// A device published faster than the broker takes messages from one client: `slowed` of its
/// messages were made to wait, `dropped` (QoS 0) were not taken.
pub async fn too_fast(
    db: &PgPool,
    username: &str,
    at: OffsetDateTime,
    slowed: u32,
    dropped: u32,
) -> Result<()> {
    let Some((project, hw)) = parse_username(username) else {
        return Ok(());
    };
    sqlx::query(
        "UPDATE devices.devices d
            SET slowed_at = CASE WHEN $4 > 0 THEN $3 ELSE d.slowed_at END,
                dropped_at = CASE WHEN $5 > 0 THEN $3 ELSE d.dropped_at END,
                dropped_messages = d.dropped_messages + $5
         FROM core.projects p
         WHERE p.id = d.project_id AND p.slug = $1 AND d.hardware_id = $2",
    )
    .bind(project)
    .bind(hw)
    .bind(at)
    .bind(i64::from(slowed))
    .bind(i64::from(dropped))
    .execute(db)
    .await?;
    Ok(())
}

/// Devices that sent something: (project, hardware_id, when). Written in one statement.
pub async fn touch(db: &PgPool, seen: &[(String, String, OffsetDateTime)]) -> Result<()> {
    if seen.is_empty() {
        return Ok(());
    }
    let projects: Vec<&str> = seen.iter().map(|s| s.0.as_str()).collect();
    let hws: Vec<&str> = seen.iter().map(|s| s.1.as_str()).collect();
    let ats: Vec<OffsetDateTime> = seen.iter().map(|s| s.2).collect();
    sqlx::query(
        "UPDATE devices.devices d SET last_seen_at = greatest(d.last_seen_at, s.at)
         FROM unnest($1::text[], $2::text[], $3::timestamptz[]) AS s(project, hw, at)
         JOIN core.projects p ON p.slug = s.project
         WHERE d.project_id = p.id AND d.hardware_id = s.hw",
    )
    .bind(&projects)
    .bind(&hws)
    .bind(&ats)
    .execute(db)
    .await?;
    Ok(())
}

/// Keep the device's latest health report. Returns its id if the device exists.
pub async fn set_health(
    db: &PgPool,
    project: &str,
    hw: &str,
    health: &serde_json::Value,
    at: OffsetDateTime,
) -> Result<Option<Uuid>> {
    Ok(sqlx::query_scalar(
        "UPDATE devices.devices d SET health = $3, health_at = $4,
                last_seen_at = greatest(d.last_seen_at, $4)
         FROM core.projects p
         WHERE p.id = d.project_id AND p.slug = $1 AND d.hardware_id = $2
         RETURNING d.id",
    )
    .bind(project)
    .bind(hw)
    .bind(Json(health))
    .bind(at)
    .fetch_optional(db)
    .await?)
}

/// Make the database agree with the broker's list of connected usernames, taken at `as_of`.
/// A connect or disconnect event newer than the list wins: the list is a snapshot, and a
/// device may have come or gone while it was being fetched. Those in `left` stay as they are:
/// their connection ended just now, and they may be back.
pub async fn reconcile(
    db: &PgPool,
    connected: &HashSet<String>,
    left: &HashSet<String>,
    as_of: OffsetDateTime,
) -> Result<Vec<Change>> {
    let rows: Vec<(Uuid, String, String, bool)> = sqlx::query_as(
        "SELECT d.id, p.slug, d.hardware_id, d.online
         FROM devices.devices d JOIN core.projects p ON p.id = d.project_id",
    )
    .fetch_all(db)
    .await?;
    let now = OffsetDateTime::now_utc();
    let mut changes = Vec::new();
    for (device_id, project, hardware_id, online) in rows {
        let username = format!("{project}:{hardware_id}");
        let is_connected = connected.contains(&username);
        if is_connected == online || (!is_connected && left.contains(&username)) {
            continue;
        }
        let changed = sqlx::query(
            "UPDATE devices.devices SET online = $2,
                    connected_at = CASE WHEN $2 THEN $3 ELSE connected_at END,
                    last_seen_at = CASE WHEN $2 THEN greatest(last_seen_at, $3) ELSE last_seen_at END
             WHERE id = $1 AND online = $5
               AND (connected_at IS NULL OR connected_at <= $4)
               AND NOT EXISTS (SELECT 1 FROM devices.presence_events e
                                WHERE e.device_id = $1 AND e.at > $4)",
        )
        .bind(device_id)
        .bind(is_connected)
        .bind(now)
        .bind(as_of)
        .bind(online)
        .execute(db)
        .await?
        .rows_affected();
        if changed == 0 {
            continue;
        }
        let c = Change {
            device_id,
            project,
            hardware_id,
            online: is_connected,
            at: now,
            reason: Some("reconciled with the broker".into()),
        };
        record(db, &c).await?;
        changes.push(c);
    }
    Ok(changes)
}

/// Online and offline stretches over the last `hours`.
pub async fn history(db: &PgPool, id: Uuid, hours: i64) -> Result<ConnectionHistory> {
    if !(1..=24 * 30).contains(&hours) {
        return Err(Error::invalid("hours must be 1-720"));
    }
    let to = OffsetDateTime::now_utc();
    let row: Option<(bool, OffsetDateTime)> =
        sqlx::query_as("SELECT online, claimed_at FROM devices.devices WHERE id = $1")
            .bind(id)
            .fetch_optional(db)
            .await?;
    let (online_now, claimed_at) = row.ok_or_else(|| Error::not_found("device not found"))?;
    // Nothing to show from before the device existed.
    let from = (to - time::Duration::hours(hours)).max(claimed_at);
    // The state at the start of the window is the last event before it.
    let before: Option<bool> = sqlx::query_scalar(
        "SELECT online FROM devices.presence_events WHERE device_id = $1 AND at < $2
         ORDER BY at DESC, id DESC LIMIT 1",
    )
    .bind(id)
    .bind(from)
    .fetch_optional(db)
    .await?;
    let events: Vec<(OffsetDateTime, bool, Option<String>)> = sqlx::query_as(
        "SELECT at, online, reason FROM devices.presence_events
         WHERE device_id = $1 AND at >= $2 ORDER BY at, id",
    )
    .bind(id)
    .bind(from)
    .fetch_all(db)
    .await?;
    Ok(build_history(from, to, before, &events, online_now))
}

fn build_history(
    from: OffsetDateTime,
    to: OffsetDateTime,
    before: Option<bool>,
    events: &[(OffsetDateTime, bool, Option<String>)],
    online_now: bool,
) -> ConnectionHistory {
    // With no history at all, assume the current state held for the whole window.
    let mut state = before.unwrap_or_else(|| events.first().map_or(online_now, |e| !e.1));
    let mut start = from;
    let mut reason: Option<String> = None;
    let mut segments: Vec<ConnectionSegment> = Vec::new();
    let mut drops = 0;
    for (at, online, why) in events {
        if *online == state {
            continue;
        }
        if *at > start {
            segments.push(ConnectionSegment {
                from: start,
                to: *at,
                online: state,
                reason: reason.take(),
            });
        }
        if !online {
            drops += 1;
            reason = why.clone();
        } else {
            reason = None;
        }
        state = *online;
        start = (*at).max(from);
    }
    segments.push(ConnectionSegment {
        from: start,
        to,
        online: state,
        reason,
    });
    let total = (to - from).as_seconds_f64();
    let up: f64 = segments
        .iter()
        .filter(|s| s.online)
        .map(|s| (s.to - s.from).as_seconds_f64())
        .sum();
    ConnectionHistory {
        from,
        to,
        connected_ratio: if total > 0.0 { up / total } else { 0.0 },
        segments,
        drops,
    }
}

/// How many of `project`'s approved devices were online over the last `hours`, as about 48
/// points (every 30 minutes for a day, every 3 hours for a week, every 15 for a month), with
/// the lowest moment. Rebuilt from the presence events, so a day without events reads flat.
pub async fn fleet_online(db: &PgPool, project: &str, hours: i64) -> Result<FleetOnline> {
    if !(1..=24 * KEEP_DAYS as i64).contains(&hours) {
        return Err(Error::invalid("hours must be 1-720"));
    }
    let to = OffsetDateTime::now_utc();
    let from = to - time::Duration::hours(hours);
    // Round the step to 5 minutes so the points fall on readable times.
    let step = ((hours * 3600 / 48 + 299) / 300 * 300).max(300);

    let devices: Vec<(Uuid, bool, OffsetDateTime)> = sqlx::query_as(
        "SELECT d.id, d.online, COALESCE(d.approved_at, d.claimed_at)
           FROM devices.devices d JOIN core.projects p ON p.id = d.project_id
          WHERE p.slug = $1 AND d.status = 'active'",
    )
    .bind(project)
    .fetch_all(db)
    .await?;
    let ids: Vec<Uuid> = devices.iter().map(|d| d.0).collect();
    // Each device's state when the window opens: its last event before it.
    let before: Vec<(Uuid, bool)> = sqlx::query_as(
        "SELECT DISTINCT ON (device_id) device_id, online FROM devices.presence_events
          WHERE device_id = ANY($1) AND at < $2 ORDER BY device_id, at DESC, id DESC",
    )
    .bind(&ids)
    .bind(from)
    .fetch_all(db)
    .await?;
    let events: Vec<(Uuid, OffsetDateTime, bool)> = sqlx::query_as(
        "SELECT device_id, at, online FROM devices.presence_events
          WHERE device_id = ANY($1) AND at >= $2 AND at <= $3 ORDER BY at, id",
    )
    .bind(&ids)
    .bind(from)
    .bind(to)
    .fetch_all(db)
    .await?;
    Ok(build_fleet_online(
        from, to, step, &devices, &before, &events,
    ))
}

fn build_fleet_online(
    from: OffsetDateTime,
    to: OffsetDateTime,
    step: i64,
    devices: &[(Uuid, bool, OffsetDateTime)],
    before: &[(Uuid, bool)],
    events: &[(Uuid, OffsetDateTime, bool)],
) -> FleetOnline {
    let before: HashMap<Uuid, bool> = before.iter().copied().collect();
    let mut first: HashMap<Uuid, bool> = HashMap::new();
    for (id, _, online) in events {
        first.entry(*id).or_insert(*online);
    }
    // A device counts from when it joined, in the state it had then: the last event before
    // the window, else the opposite of its first event in it, else what it is now.
    let mut state: HashMap<Uuid, Option<bool>> = HashMap::new();
    let mut changes: Vec<(OffsetDateTime, Uuid, Option<bool>)> = Vec::new();
    for (id, online_now, joined) in devices {
        let start = before
            .get(id)
            .copied()
            .or_else(|| first.get(id).map(|o| !o))
            .unwrap_or(*online_now);
        if *joined <= from {
            state.insert(*id, Some(start));
        } else {
            state.insert(*id, None);
            if *joined <= to {
                changes.push((*joined, *id, Some(start)));
            }
        }
    }
    for (id, at, online) in events {
        changes.push((*at, *id, Some(*online)));
    }
    changes.sort_by_key(|c| c.0);

    let mut online: i64 = state.values().filter(|s| **s == Some(true)).count() as i64;
    let mut lowest = FleetOnlinePoint { at: from, online };
    let mut points = Vec::new();
    let mut next = from;
    let mut i = 0;
    loop {
        // Apply every change up to this point, noting the lowest count on the way.
        while i < changes.len() && changes[i].0 <= next {
            let (at, id, to_state) = changes[i];
            let was = state.get(&id).copied().flatten();
            if was == Some(true) {
                online -= 1;
            }
            if to_state == Some(true) {
                online += 1;
            }
            state.insert(id, to_state);
            if online < lowest.online {
                lowest = FleetOnlinePoint { at, online };
            }
            i += 1;
        }
        points.push(FleetOnlinePoint { at: next, online });
        if next >= to {
            break;
        }
        next = (next + time::Duration::seconds(step)).min(to);
    }
    FleetOnline {
        from,
        to,
        step,
        points,
        joined: devices.len() as i64,
        lowest: if devices.is_empty() {
            None
        } else {
            Some(lowest)
        },
    }
}

/// Drop presence events older than 30 days.
pub async fn prune(db: &PgPool) -> Result<u64> {
    let done = sqlx::query(
        "DELETE FROM devices.presence_events WHERE at < now() - make_interval(days => $1)",
    )
    .bind(KEEP_DAYS)
    .execute(db)
    .await?;
    Ok(done.rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(min: i64) -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1_794_000_000 + min * 60).unwrap()
    }

    #[test]
    fn usernames() {
        assert_eq!(parse_username("sl:SL-GW-0142"), Some(("sl", "SL-GW-0142")));
        assert_eq!(parse_username("floor"), None);
        assert_eq!(parse_username(":x"), None);
    }

    #[test]
    fn fleet_online_counts_over_the_window() {
        let (a, b, c) = (Uuid::from_u128(1), Uuid::from_u128(2), Uuid::from_u128(3));
        // a: online all along. b: drops 20-35. c: joins at 50, online, no events.
        let devices = vec![(a, true, t(-100)), (b, true, t(-100)), (c, true, t(50))];
        let before = vec![(a, true), (b, true)];
        let events = vec![(b, t(20), false), (b, t(35), true)];
        let f = build_fleet_online(t(0), t(60), 600, &devices, &before, &events);
        let counts: Vec<i64> = f.points.iter().map(|p| p.online).collect();
        // Points at 0, 10, 20, 30, 40, 50, 60.
        assert_eq!(counts, vec![2, 2, 1, 1, 2, 3, 3]);
        assert_eq!(f.joined, 3);
        let low = f.lowest.unwrap();
        assert_eq!((low.at, low.online), (t(20), 1));
    }

    #[test]
    fn history_splits_into_segments() {
        // Online all along, one 10-minute drop in a 100-minute window.
        let events = vec![
            (t(30), false, Some("keepalive_timeout".to_owned())),
            (t(40), true, None),
        ];
        let h = build_history(t(0), t(100), Some(true), &events, true);
        assert_eq!(h.drops, 1);
        assert_eq!(h.segments.len(), 3);
        assert_eq!(h.segments[1].reason.as_deref(), Some("keepalive_timeout"));
        assert!((h.connected_ratio - 0.9).abs() < 1e-9);

        // No events at all: the current state for the whole window.
        let h = build_history(t(0), t(100), None, &[], false);
        assert_eq!(h.segments.len(), 1);
        assert_eq!(h.connected_ratio, 0.0);

        // First event is a connect: offline before it.
        let h = build_history(t(0), t(100), None, &[(t(50), true, None)], true);
        assert!((h.connected_ratio - 0.5).abs() < 1e-9);
        assert_eq!(h.drops, 0);
    }
}
