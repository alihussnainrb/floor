//! Rollouts: a verified release goes to its device type in rings. Each ring's devices get a
//! retained offer on `<project>/<device>/ota`; they report on `ota/status`. A device that doesn't
//! report the new version within `install_minutes`, or reports a failure, has failed; when the
//! failed share of attempted devices reaches `fail_percent` the rollout pauses itself. A ring that
//! finished soaks for `soak_minutes`, then the next one starts.

use base64::Engine;
use floor::api::{DownloadUrlRequest, Rollout, RolloutRing, RolloutState, StartRollout};
use floor_core::{Error, Result};
use serde::Deserialize;
use serde_json::json;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::releases::{self, event};
use crate::{ReleasesState, RolloutNews};

const DEFAULT_RINGS: [i32; 3] = [5, 25, 100];
/// Offers carry download links valid this long (the most S3 allows).
const LINK_SECS: u64 = 7 * 24 * 3600;

#[derive(sqlx::FromRow)]
struct RolloutRow {
    state: String,
    rings: Vec<i32>,
    ring: i32,
    ring_done_at: Option<OffsetDateTime>,
    soak_minutes: i32,
    fail_percent: i32,
    install_minutes: i32,
    started_by: String,
    started_at: OffsetDateTime,
    paused_reason: Option<String>,
    finished_at: Option<OffsetDateTime>,
}

fn state_of(s: &str) -> RolloutState {
    match s {
        "paused" => RolloutState::Paused,
        "complete" => RolloutState::Complete,
        "aborted" => RolloutState::Aborted,
        _ => RolloutState::Rolling,
    }
}

pub(crate) async fn summary(s: &ReleasesState, id: Uuid) -> Result<Option<Rollout>> {
    let Some(r): Option<RolloutRow> = sqlx::query_as(
        "SELECT state, rings, ring, ring_done_at, soak_minutes, fail_percent, install_minutes,
                started_by, started_at, paused_reason, finished_at
           FROM releases.rollouts WHERE release_id = $1",
    )
    .bind(id)
    .fetch_optional(&s.db)
    .await?
    else {
        return Ok(None);
    };
    let counts: Vec<(i32, String, i64)> = sqlx::query_as(
        "SELECT ring, state, count(*) FROM releases.targets WHERE release_id = $1 GROUP BY 1, 2",
    )
    .bind(id)
    .fetch_all(&s.db)
    .await?;
    let count = |ring: Option<i32>, f: &dyn Fn(&str) -> bool| -> i64 {
        counts
            .iter()
            .filter(|(r, st, _)| ring.is_none_or(|x| x == *r) && f(st))
            .map(|(_, _, n)| n)
            .sum()
    };
    let rings = r
        .rings
        .iter()
        .enumerate()
        .map(|(i, pct)| {
            let ring = i as i32 + 1;
            RolloutRing {
                ring,
                percent: *pct,
                devices: count(Some(ring), &|_| true),
                installed: count(Some(ring), &|st| st == "installed"),
                failed: count(Some(ring), &|st| st == "failed"),
                in_progress: count(Some(ring), &|st| {
                    matches!(st, "offered" | "downloading" | "installing")
                }),
            }
        })
        .collect();
    let attempted = count(None, &|st| st != "waiting");
    let failed = count(None, &|st| st == "failed");
    let soak_until = r
        .ring_done_at
        .filter(|_| r.state == "rolling" && (r.ring as usize) < r.rings.len())
        .map(|t| t + time::Duration::minutes(i64::from(r.soak_minutes)));
    Ok(Some(Rollout {
        state: state_of(&r.state),
        ring: r.ring,
        rings,
        soak_minutes: r.soak_minutes,
        fail_percent: r.fail_percent,
        install_minutes: r.install_minutes,
        failure_rate: if attempted > 0 {
            failed as f64 * 100.0 / attempted as f64
        } else {
            0.0
        },
        attempted,
        failed,
        installed: count(None, &|st| st == "installed"),
        total: count(None, &|_| true),
        paused_reason: r.paused_reason,
        started_by: r.started_by,
        started_at: r.started_at,
        soak_until,
        finished_at: r.finished_at,
    }))
}

fn check_rings(rings: &[i32]) -> Result<()> {
    let ok = !rings.is_empty()
        && rings.len() <= 10
        && rings.windows(2).all(|w| w[0] < w[1])
        && rings.iter().all(|p| (1..=100).contains(p))
        && rings.last() == Some(&100);
    if ok {
        Ok(())
    } else {
        Err(Error::invalid(
            "rings are rising percentages of the devices that end at 100, e.g. [5, 25, 100]",
        ))
    }
}

/// How many of `n` devices each ring holds (cumulative `rings`); the first ring gets at least one.
pub(crate) fn ring_sizes(n: usize, rings: &[i32]) -> Vec<usize> {
    let mut out = Vec::with_capacity(rings.len());
    let mut taken = 0usize;
    for (i, pct) in rings.iter().enumerate() {
        let mut upto = (n * (*pct as usize)).div_ceil(100);
        if i == 0 && n > 0 {
            upto = upto.max(1);
        }
        let upto = upto.clamp(taken, n);
        out.push(upto - taken);
        taken = upto;
    }
    out
}

pub async fn start(
    s: &ReleasesState,
    slug: &str,
    id: Uuid,
    input: StartRollout,
    by: &str,
) -> Result<Rollout> {
    let r = releases::row(s, slug, id).await?;
    if r.status != "verified" {
        return Err(Error::conflict(
            "only a verified release can roll out; run verify first",
        ));
    }
    if summary(s, id).await?.is_some() {
        return Err(Error::conflict("this release already has a rollout"));
    }
    let rings = input.rings.unwrap_or_else(|| DEFAULT_RINGS.to_vec());
    check_rings(&rings)?;
    let soak = input.soak_minutes.unwrap_or(60);
    let fail = input.fail_percent.unwrap_or(5);
    let install = input.install_minutes.unwrap_or(15);
    if !(0..=10080).contains(&soak) || !(1..=100).contains(&fail) || !(1..=1440).contains(&install)
    {
        return Err(Error::invalid(
            "soak_minutes is 0-10080, fail_percent 1-100, install_minutes 1-1440",
        ));
    }
    // Every active device of the type on the channel (beta releases: devices labelled
    // channel=beta), in an order fixed per release.
    let devices: Vec<(Uuid, String, Option<String>)> = sqlx::query_as(
        "SELECT d.id, d.hardware_id, d.firmware_version FROM devices.devices d
          WHERE d.project_id = $1 AND d.status = 'active' AND d.kind = $2
            AND ($3 = 'stable' OR d.labels ->> 'channel' = 'beta')
            AND ($4::text[] IS NULL OR d.hardware_id = ANY($4))
          ORDER BY md5(d.id::text || $5::text)",
    )
    .bind(r.project_id)
    .bind(&r.target)
    .bind(&r.channel)
    .bind(input.devices.as_ref())
    .bind(id.to_string())
    .fetch_all(&s.db)
    .await?;
    if devices.is_empty() {
        return Err(Error::invalid(format!(
            "{slug} has no active {} device on the {} channel",
            r.target, r.channel
        )));
    }
    // A device holds one offer at a time (its retained `ota` message): a second rollout would
    // replace the first one's offer, and the first would wait for a report that never comes.
    let ids: Vec<Uuid> = devices.iter().map(|(d, _, _)| *d).collect();
    let busy: Vec<(String, String)> = sqlx::query_as(
        "SELECT d.hardware_id, rel.version FROM releases.targets t
           JOIN releases.rollouts ro ON ro.release_id = t.release_id
           JOIN releases.releases rel ON rel.id = t.release_id
           JOIN devices.devices d ON d.id = t.device_id
          WHERE t.device_id = ANY($1) AND t.release_id <> $2
            AND ro.state IN ('rolling', 'paused')
            AND t.state IN ('waiting', 'offered', 'downloading', 'installing')
          LIMIT 3",
    )
    .bind(&ids)
    .bind(id)
    .fetch_all(&s.db)
    .await?;
    if let Some((hw, version)) = busy.first() {
        return Err(Error::conflict(format!(
            "{hw} is still in the rollout of {version}; finish or abort that one first"
        )));
    }
    let sizes = ring_sizes(devices.len(), &rings);
    let mut tx = s.db.begin().await?;
    sqlx::query(
        "INSERT INTO releases.rollouts
             (release_id, state, rings, ring, soak_minutes, fail_percent, install_minutes, started_by)
         VALUES ($1, 'rolling', $2, 1, $3, $4, $5, $6)",
    )
    .bind(id)
    .bind(&rings)
    .bind(soak)
    .bind(fail)
    .bind(install)
    .bind(by)
    .execute(&mut *tx)
    .await?;
    let mut it = devices.iter();
    for (ring, size) in sizes.iter().enumerate() {
        for (device, _, firmware) in it.by_ref().take(*size) {
            sqlx::query(
                "INSERT INTO releases.targets (release_id, device_id, ring, from_version)
                 VALUES ($1, $2, $3, $4)",
            )
            .bind(id)
            .bind(device)
            .bind(ring as i32 + 1)
            .bind(if r.kind == "firmware" {
                firmware.clone()
            } else {
                None
            })
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;
    event(
        s,
        id,
        &format!(
            "Rollout started to {} devices in rings of {}",
            devices.len(),
            sizes
                .iter()
                .map(|n| n.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Some(by),
    )
    .await;
    tick(s).await.ok();
    Ok(summary(s, id).await?.expect("just started"))
}

async fn set_state(
    s: &ReleasesState,
    slug: &str,
    id: Uuid,
    from: &[&str],
    to: &str,
    reason: Option<&str>,
) -> Result<()> {
    releases::row(s, slug, id).await?;
    let from: Vec<String> = from.iter().map(|x| x.to_string()).collect();
    let done = sqlx::query(
        "UPDATE releases.rollouts SET state = $2, paused_reason = $3,
                finished_at = CASE WHEN $2 IN ('complete', 'aborted') THEN now() ELSE finished_at END
          WHERE release_id = $1 AND state = ANY($4)",
    )
    .bind(id)
    .bind(to)
    .bind(reason)
    .bind(&from)
    .execute(&s.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::conflict(format!(
            "the rollout can't go to {to} from where it is"
        )));
    }
    Ok(())
}

pub async fn pause(
    s: &ReleasesState,
    slug: &str,
    id: Uuid,
    reason: &str,
    by: &str,
) -> Result<Rollout> {
    let reason = if reason.trim().is_empty() {
        "paused by hand"
    } else {
        reason.trim()
    };
    set_state(s, slug, id, &["rolling"], "paused", Some(reason)).await?;
    event(s, id, &format!("Paused: \"{reason}\""), Some(by)).await;
    Ok(summary(s, id).await?.expect("exists"))
}

pub async fn resume(s: &ReleasesState, slug: &str, id: Uuid, by: &str) -> Result<Rollout> {
    set_state(s, slug, id, &["paused"], "rolling", None).await?;
    // Resuming accepts the failures so far; only new ones count towards the next pause.
    sqlx::query(
        "UPDATE releases.rollouts r SET
                base_failed = (SELECT count(*) FROM releases.targets t
                                WHERE t.release_id = r.release_id AND t.state = 'failed'),
                base_attempted = (SELECT count(*) FROM releases.targets t
                                   WHERE t.release_id = r.release_id AND t.state <> 'waiting')
          WHERE release_id = $1",
    )
    .bind(id)
    .execute(&s.db)
    .await?;
    event(s, id, "Resumed", Some(by)).await;
    tick(s).await.ok();
    Ok(summary(s, id).await?.expect("exists"))
}

/// Stop offering: devices that haven't started are told to forget the offer.
pub async fn abort(s: &ReleasesState, slug: &str, id: Uuid, by: &str) -> Result<Rollout> {
    set_state(s, slug, id, &["rolling", "paused"], "aborted", None).await?;
    let offered: Vec<(String, String)> = sqlx::query_as(
        "SELECT p.slug, d.hardware_id FROM releases.targets t
           JOIN devices.devices d ON d.id = t.device_id JOIN core.projects p ON p.id = d.project_id
          WHERE t.release_id = $1 AND t.state = 'offered'",
    )
    .bind(id)
    .fetch_all(&s.db)
    .await?;
    for (slug, hw) in offered {
        clear_offer(s, &slug, &hw).await;
    }
    event(s, id, "Aborted", Some(by)).await;
    Ok(summary(s, id).await?.expect("exists"))
}

/// Skip the soak and open every remaining ring now.
pub async fn advance(s: &ReleasesState, slug: &str, id: Uuid, by: &str) -> Result<Rollout> {
    releases::row(s, slug, id).await?;
    let done = sqlx::query(
        "UPDATE releases.rollouts SET ring = cardinality(rings), ring_started_at = now(),
                ring_done_at = NULL
          WHERE release_id = $1 AND state = 'rolling' AND ring < cardinality(rings)",
    )
    .bind(id)
    .execute(&s.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::conflict(
            "only a rolling rollout before its last ring can advance",
        ));
    }
    event(s, id, "Advanced to everyone", Some(by)).await;
    tick(s).await.ok();
    Ok(summary(s, id).await?.expect("exists"))
}

async fn clear_offer(s: &ReleasesState, slug: &str, hw: &str) {
    // An empty retained message removes the retained offer.
    let topic = format!("{slug}/{hw}/ota");
    if let Err(e) = s.publish(&topic, b"", true).await {
        tracing::debug!(%topic, error = %e, "clearing an offer failed");
    }
}

/// One pass over every rolling rollout.
pub(crate) async fn tick(s: &ReleasesState) -> anyhow::Result<()> {
    // Two rounds at once would both see a ring finish and both start the next.
    let _one_round = s.ticking.lock().await;
    let ids: Vec<Uuid> =
        sqlx::query_scalar("SELECT release_id FROM releases.rollouts WHERE state = 'rolling'")
            .fetch_all(&s.db)
            .await?;
    for id in ids {
        if let Err(e) = tick_one(s, id).await {
            tracing::warn!(release = %id, error = %e, "rollout step failed");
        }
    }
    Ok(())
}

/// Stops a rolling rollout for a person to look at, and tells them.
async fn pause_itself(s: &ReleasesState, id: Uuid, reason: &str) -> anyhow::Result<()> {
    let done = sqlx::query(
        "UPDATE releases.rollouts SET state = 'paused', paused_reason = $2
          WHERE release_id = $1 AND state = 'rolling'",
    )
    .bind(id)
    .bind(reason)
    .execute(&s.db)
    .await?;
    // Someone paused or aborted it meanwhile: theirs stands.
    if done.rows_affected() > 0 {
        event(s, id, &format!("Paused itself: {reason}"), None).await;
        tell(s, id, "release.paused").await;
    }
    Ok(())
}

/// Passes on what the rollout just did by itself. The rollout doesn't wait on it, and it
/// can't fail it: the timeline has it either way.
async fn tell(s: &ReleasesState, id: Uuid, kind: &'static str) {
    let Some(listener) = &s.listener else { return };
    let news = async {
        let ro = summary(s, id).await?;
        let (project, target, file_kind, version): (String, String, String, String) =
            sqlx::query_as(
                "SELECT p.slug, r.target, r.kind, r.version
                   FROM releases.releases r JOIN core.projects p ON p.id = r.project_id
                  WHERE r.id = $1",
            )
            .bind(id)
            .fetch_one(&s.db)
            .await?;
        anyhow::Ok(ro.map(|ro| RolloutNews {
            project,
            kind,
            started_by: ro.started_by,
            data: json!({
                "release": id, "target": target, "kind": file_kind, "version": version,
                "installed": ro.installed, "failed": ro.failed, "total": ro.total,
                "reason": ro.paused_reason,
            }),
        }))
    };
    match news.await {
        Ok(Some(news)) => {
            tokio::spawn(listener(news));
        }
        Ok(None) => {}
        Err(e) => tracing::warn!(release = %id, error = %e, "telling about a rollout failed"),
    }
}

async fn tick_one(s: &ReleasesState, id: Uuid) -> anyhow::Result<()> {
    // Silent devices fail.
    let timed_out: Vec<String> = sqlx::query_scalar(
        "UPDATE releases.targets t SET state = 'failed',
                error = 'no report within ' || r.install_minutes || ' min', updated_at = now()
           FROM releases.rollouts r
          WHERE t.release_id = $1 AND r.release_id = t.release_id
            AND t.state IN ('offered', 'downloading', 'installing')
            AND t.offered_at < now() - make_interval(mins => r.install_minutes)
         RETURNING (SELECT hardware_id FROM devices.devices WHERE id = t.device_id)",
    )
    .bind(id)
    .fetch_all(&s.db)
    .await?;
    for hw in &timed_out {
        event(s, id, &format!("{hw} didn't report in time"), None).await;
    }
    let Some(ro) = summary(s, id).await? else {
        return Ok(());
    };
    if ro.state != RolloutState::Rolling {
        return Ok(());
    }
    // Too many failures since it started (or was last resumed): stop and let a person look.
    let (base_failed, base_attempted): (i32, i32) = sqlx::query_as(
        "SELECT base_failed, base_attempted FROM releases.rollouts WHERE release_id = $1",
    )
    .bind(id)
    .fetch_one(&s.db)
    .await?;
    let failed = ro.failed - i64::from(base_failed);
    let attempted = ro.attempted - i64::from(base_attempted);
    if failed > 0 && failed * 100 >= i64::from(ro.fail_percent) * attempted {
        let reason = format!(
            "{failed} of {attempted} attempted devices failed{} ({:.0}% ≥ {}%)",
            if base_attempted > 0 {
                " since it was resumed"
            } else {
                ""
            },
            failed as f64 * 100.0 / attempted.max(1) as f64,
            ro.fail_percent
        );
        return pause_itself(s, id, &reason).await;
    }
    // The current ring finished: soak, then the next ring (or done).
    let current = ro.rings.iter().find(|r| r.ring == ro.ring);
    let finished = current.is_none_or(|r| r.installed + r.failed == r.devices);
    // The next ring that has devices: small fleets leave some rings empty.
    let next_ring = ro
        .rings
        .iter()
        .find(|r| r.ring > ro.ring && r.devices > 0)
        .map(|r| r.ring);
    if finished {
        let row: (Option<OffsetDateTime>, i32) = sqlx::query_as(
            "SELECT ring_done_at, cardinality(rings) FROM releases.rollouts WHERE release_id = $1",
        )
        .bind(id)
        .fetch_one(&s.db)
        .await?;
        let (done_at, last) = row;
        if ro.ring >= last || next_ring.is_none() {
            sqlx::query("UPDATE releases.rollouts SET state = 'complete', finished_at = now() WHERE release_id = $1")
                .bind(id)
                .execute(&s.db)
                .await?;
            event(
                s,
                id,
                &format!("Complete: {} installed, {} failed", ro.installed, ro.failed),
                None,
            )
            .await;
            tell(s, id, "release.completed").await;
            return Ok(());
        }
        match done_at {
            None => {
                sqlx::query(
                    "UPDATE releases.rollouts SET ring_done_at = now() WHERE release_id = $1",
                )
                .bind(id)
                .execute(&s.db)
                .await?;
                if let Some(c) = current {
                    event(
                        s,
                        id,
                        &format!(
                            "Ring {} finished: {} installed, {} failed; soaking {} min",
                            c.ring, c.installed, c.failed, ro.soak_minutes
                        ),
                        None,
                    )
                    .await;
                }
                if ro.soak_minutes > 0 && current.is_some_and(|c| c.devices > 0) {
                    return Ok(());
                }
            }
            Some(t)
                if current.is_some_and(|c| c.devices > 0)
                    && OffsetDateTime::now_utc()
                        < t + time::Duration::minutes(i64::from(ro.soak_minutes)) =>
            {
                return Ok(());
            }
            Some(_) => {}
        }
        let next = next_ring.unwrap_or(ro.ring + 1);
        sqlx::query("UPDATE releases.rollouts SET ring = $2, ring_started_at = now(), ring_done_at = NULL WHERE release_id = $1")
            .bind(id)
            .bind(next)
            .execute(&s.db)
            .await?;
        let n = ro
            .rings
            .iter()
            .find(|r| r.ring == next)
            .map_or(0, |r| r.devices);
        event(s, id, &format!("Ring {next} started ({n} devices)"), None).await;
    }
    offer_waiting(s, id).await
}

/// Offer the release to waiting devices of the open rings.
async fn offer_waiting(s: &ReleasesState, id: Uuid) -> anyhow::Result<()> {
    let waiting: Vec<(Uuid, String, String)> = sqlx::query_as(
        "SELECT t.device_id, p.slug, d.hardware_id FROM releases.targets t
           JOIN releases.rollouts r ON r.release_id = t.release_id
           JOIN devices.devices d ON d.id = t.device_id
           JOIN core.projects p ON p.id = d.project_id
          WHERE t.release_id = $1 AND t.state = 'waiting' AND t.ring <= r.ring",
    )
    .bind(id)
    .fetch_all(&s.db)
    .await?;
    if waiting.is_empty() {
        return Ok(());
    }
    let Some(data) = &s.data else { return Ok(()) };
    #[allow(clippy::type_complexity)]
    let (slug, target, kind, version, sha, size, sig, key, blob_key, etag): (String, String, String, String, String, i64, Vec<u8>, Option<String>, String, Option<String>) =
        sqlx::query_as(
            "SELECT p.slug, r.target, r.kind, r.version, r.sha256, r.size_bytes, r.signature, k.name, r.blob_key, r.etag
               FROM releases.releases r JOIN core.projects p ON p.id = r.project_id
               LEFT JOIN releases.signing_keys k ON k.id = r.key_id WHERE r.id = $1",
        )
        .bind(id)
        .fetch_one(&s.db)
        .await?;
    // The file must still be the one that was verified: an upload URL can outlive verification.
    if let Some(verified) = &etag {
        let now = floor_data::blob::etag(data, &slug, &blob_key).await?;
        if now.as_deref() != Some(verified.as_str()) {
            let reason = "the release file changed after it was verified; announce it again";
            sqlx::query(
                "UPDATE releases.releases SET status = 'rejected', problem = $2 WHERE id = $1",
            )
            .bind(id)
            .bind(reason)
            .execute(&s.db)
            .await?;
            return pause_itself(s, id, reason).await;
        }
    }
    let url = floor_data::blob::download_url(
        data,
        &slug,
        DownloadUrlRequest {
            key: blob_key,
            expires_in: Some(LINK_SECS),
            filename: None,
        },
    )
    .await?;
    let offer = json!({
        "release": id, "target": target, "kind": kind, "version": version,
        "url": url.url, "sha256": sha, "size": size,
        "signature": base64::engine::general_purpose::STANDARD.encode(&sig),
        "key": key, "offered_at": OffsetDateTime::now_utc().unix_timestamp(),
    });
    for (device, slug, hw) in waiting {
        let topic = format!("{slug}/{hw}/ota");
        if let Err(e) = s.publish(&topic, offer.to_string().as_bytes(), true).await {
            tracing::warn!(%topic, error = %e, "offering a release failed; retrying next round");
            continue;
        }
        sqlx::query(
            "UPDATE releases.targets SET state = 'offered', offered_at = now(), updated_at = now()
              WHERE release_id = $1 AND device_id = $2 AND state = 'waiting'",
        )
        .bind(id)
        .bind(device)
        .execute(&s.db)
        .await?;
    }
    Ok(())
}

/// What a device reports on `<project>/<device>/ota/status`.
#[derive(Debug, Deserialize)]
struct Status {
    release: Uuid,
    state: String,
    progress: Option<i32>,
    error: Option<String>,
    version: Option<String>,
}

pub(crate) async fn on_status(
    s: &ReleasesState,
    slug: &str,
    hw: &str,
    payload: &[u8],
) -> anyhow::Result<()> {
    let st: Status = serde_json::from_slice(payload)?;
    let state = match st.state.as_str() {
        "downloading" | "installing" | "installed" | "failed" => st.state.as_str(),
        "rolled_back" => "failed",
        other => anyhow::bail!("unknown state {other:?}"),
    };
    let error = match st.state.as_str() {
        "rolled_back" => Some(st.error.clone().unwrap_or_else(|| "rolled back".into())),
        "failed" => Some(st.error.clone().unwrap_or_else(|| "failed".into())),
        _ => None,
    };
    let row: Option<(Uuid, String, String)> = sqlx::query_as(
        "UPDATE releases.targets t SET state = $4, progress = $5, error = $6, updated_at = now()
           FROM devices.devices d, core.projects p, releases.releases r
          WHERE t.release_id = $1 AND d.id = t.device_id AND p.id = d.project_id
            AND p.slug = $2 AND d.hardware_id = $3 AND r.id = t.release_id
            AND t.state IN ('offered', 'downloading', 'installing')
         RETURNING d.id, r.kind, r.version",
    )
    .bind(st.release)
    .bind(slug)
    .bind(hw)
    .bind(state)
    .bind(st.progress.map(|p| p.clamp(0, 100)))
    .bind(&error)
    .fetch_optional(&s.db)
    .await?;
    let Some((device, kind, version)) = row else {
        return Ok(());
    };
    match state {
        "installed" => {
            if kind == "firmware" {
                sqlx::query("UPDATE devices.devices SET firmware_version = $2 WHERE id = $1")
                    .bind(device)
                    .bind(st.version.as_deref().unwrap_or(&version))
                    .execute(&s.db)
                    .await?;
            }
            clear_offer(s, slug, hw).await;
            s.wake.notify_one();
        }
        "failed" => {
            event(
                s,
                st.release,
                &format!("{hw} failed: {}", error.unwrap_or_default()),
                None,
            )
            .await;
            clear_offer(s, slug, hw).await;
            s.wake.notify_one();
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rings_split_devices() {
        assert_eq!(ring_sizes(38, &[5, 25, 100]), vec![2, 8, 28]);
        assert_eq!(ring_sizes(3, &[5, 25, 100]), vec![1, 0, 2]);
        assert_eq!(ring_sizes(1, &[5, 25, 100]), vec![1, 0, 0]);
        assert_eq!(ring_sizes(10, &[100]), vec![10]);
        assert!(check_rings(&[5, 25, 100]).is_ok());
        assert!(check_rings(&[25, 5, 100]).is_err());
        assert!(check_rings(&[5, 25]).is_err());
    }
}
