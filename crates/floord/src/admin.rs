//! The admin panel's summary: Floor's teams with what each one holds (projects, devices, its
//! databases and files), its people, and the early-access queue, in one answer for the
//! Overview, Resources, Usage and Teams pages. Super admins only (the operator router).
//!
//! A team's numbers are added up from its projects. Floor doesn't count function calls or
//! data out per team yet, so neither is here.

use std::collections::HashMap;

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use floor_core::Result;
use serde::Serialize;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::settings::SettingsState;

pub fn router(state: SettingsState) -> Router {
    Router::new()
        .route("/admin/summary", get(summary))
        .with_state(state)
}

#[derive(Serialize)]
pub struct Summary {
    pub teams: Vec<Team>,
    /// Projects that belong to no team (made by super admins before teams).
    pub unowned: Team,
    pub people: People,
    pub early_access: EarlyAccess,
    pub latest: Vec<Happening>,
    /// When the files were last counted (every 15 minutes); `None` before the first count or
    /// with no file storage set up.
    #[serde(with = "time::serde::rfc3339::option")]
    pub files_counted_at: Option<OffsetDateTime>,
}

#[derive(Serialize, Default)]
pub struct Team {
    pub slug: String,
    pub name: String,
    pub status: String,
    #[serde(with = "time::serde::rfc3339::option")]
    pub created_at: Option<OffsetDateTime>,
    pub people: i64,
    /// The first owner's email, if it has one.
    pub owner: Option<String>,
    pub projects: Vec<ProjectTotals>,
    pub devices: i64,
    pub devices_online: i64,
    pub database_bytes: i64,
    pub file_bytes: i64,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_active_at: Option<OffsetDateTime>,
}

/// One project of a team: its name and totals only (super admins don't browse inside it).
#[derive(Serialize, Clone)]
pub struct ProjectTotals {
    pub slug: String,
    pub name: String,
    pub devices: i64,
    pub database_bytes: i64,
    pub file_bytes: i64,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_deploy_at: Option<OffsetDateTime>,
}

#[derive(Serialize)]
pub struct People {
    pub total: i64,
    pub active_7d: i64,
    pub new_30d: i64,
    pub super_admins: i64,
}

#[derive(Serialize)]
pub struct EarlyAccess {
    pub waiting: i64,
    #[serde(with = "time::serde::rfc3339::option")]
    pub oldest_waiting_at: Option<OffsetDateTime>,
    pub approved: i64,
    pub declined: i64,
    pub asked_30d: i64,
    pub approved_30d: i64,
}

/// Something that happened lately, for the Overview's rail.
#[derive(Serialize)]
pub struct Happening {
    pub kind: &'static str,
    pub text: String,
    pub detail: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
}

/// An early-access request for the Latest list: name, company, status, who decided, when they
/// decided, when it was asked.
type RequestRow = (
    String,
    String,
    String,
    Option<String>,
    Option<OffsetDateTime>,
    OffsetDateTime,
);

async fn summary(State(s): State<SettingsState>) -> Result<Json<Summary>> {
    let orgs: Vec<(Uuid, String, String, String, OffsetDateTime)> = sqlx::query_as(
        "SELECT id, slug, name, status, created_at FROM identity.orgs ORDER BY created_at",
    )
    .fetch_all(&s.db)
    .await?;
    // People per team, its first owner, and when anyone in it was last seen.
    let members: Vec<(Uuid, i64, Option<String>, Option<OffsetDateTime>)> = sqlx::query_as(
        "SELECT u.org_id, count(*),
                (array_agg(u.email ORDER BY u.created_at) FILTER (WHERE u.team_role = 'owner'))[1],
                max(u.last_sign_in_at)
           FROM identity.users u WHERE u.org_id IS NOT NULL GROUP BY u.org_id",
    )
    .fetch_all(&s.db)
    .await?;
    let projects: Vec<(Option<Uuid>, String, String)> =
        sqlx::query_as("SELECT org_id, slug, name FROM core.projects ORDER BY slug")
            .fetch_all(&s.db)
            .await?;
    // The latest deploy that went live, per project.
    let deploys: Vec<(String, Option<OffsetDateTime>)> = sqlx::query_as(
        "SELECT p.slug, max(d.ready_at)
           FROM deploys.deployments d
           JOIN deploys.targets t ON t.id = d.target_id
           JOIN core.projects p ON p.id = t.project_id
          GROUP BY p.slug",
    )
    .fetch_all(&s.db)
    .await?;
    let deploys: HashMap<String, Option<OffsetDateTime>> = deploys.into_iter().collect();
    let devices: Vec<(String, i64, i64)> = sqlx::query_as(
        "SELECT p.slug, count(*), count(*) FILTER (WHERE d.online)
           FROM devices.devices d JOIN core.projects p ON p.id = d.project_id
          WHERE d.status = 'active' GROUP BY p.slug",
    )
    .fetch_all(&s.db)
    .await?;
    let devices: HashMap<String, (i64, i64)> =
        devices.into_iter().map(|(p, n, on)| (p, (n, on))).collect();

    // Database sizes come from the project database server, files from the last count.
    let databases: HashMap<String, i64> = match floor_data::databases::server(&s.data).await {
        Ok(server) => server
            .databases
            .into_iter()
            .filter_map(|d| d.size_bytes.map(|b| (d.project, b)))
            .collect(),
        Err(_) => HashMap::new(),
    };
    let (files, files_counted_at): (HashMap<String, i64>, Option<OffsetDateTime>) =
        match floor_data::blob::store_info(&s.data).await {
            Ok(store) => (
                store
                    .prefixes
                    .into_iter()
                    .filter_map(|p| {
                        p.bytes
                            .map(|b| (p.project, i64::try_from(b).unwrap_or(i64::MAX)))
                    })
                    .collect(),
                store.scanned_at,
            ),
            Err(_) => (HashMap::new(), None),
        };

    let add = |team: &mut Team, slug: &str, name: &str| {
        let (n, on) = devices.get(slug).copied().unwrap_or((0, 0));
        let project = ProjectTotals {
            slug: slug.to_owned(),
            name: name.to_owned(),
            devices: n,
            database_bytes: databases.get(slug).copied().unwrap_or(0),
            file_bytes: files.get(slug).copied().unwrap_or(0),
            last_deploy_at: deploys.get(slug).copied().flatten(),
        };
        team.devices += n;
        team.devices_online += on;
        team.database_bytes += project.database_bytes;
        team.file_bytes += project.file_bytes;
        team.projects.push(project);
    };
    let by_member: HashMap<Uuid, (i64, Option<String>, Option<OffsetDateTime>)> = members
        .into_iter()
        .map(|(id, n, owner, seen)| (id, (n, owner, seen)))
        .collect();
    let mut teams: Vec<Team> = orgs
        .iter()
        .map(|(id, slug, name, status, created_at)| {
            let (people, owner, last) = by_member.get(id).cloned().unwrap_or((0, None, None));
            Team {
                slug: slug.clone(),
                name: name.clone(),
                status: status.clone(),
                created_at: Some(*created_at),
                people,
                owner,
                last_active_at: last,
                ..Team::default()
            }
        })
        .collect();
    let index: HashMap<Uuid, usize> = orgs.iter().enumerate().map(|(i, o)| (o.0, i)).collect();
    let mut unowned = Team {
        slug: String::new(),
        name: "No team".into(),
        status: "active".into(),
        ..Team::default()
    };
    for (org, slug, name) in &projects {
        match org.and_then(|o| index.get(&o)) {
            Some(&i) => add(&mut teams[i], slug, name),
            None => add(&mut unowned, slug, name),
        }
    }

    let people: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT count(*),
                count(*) FILTER (WHERE last_sign_in_at > now() - interval '7 days'
                                 OR EXISTS (SELECT 1 FROM identity.sessions se
                                             WHERE se.user_id = u.id
                                               AND se.last_seen_at > now() - interval '7 days')),
                count(*) FILTER (WHERE created_at > now() - interval '30 days'),
                (SELECT count(*) FROM identity.superusers WHERE status <> 'disabled')
           FROM identity.users u WHERE status <> 'disabled'",
    )
    .fetch_one(&s.db)
    .await?;
    let early: (i64, Option<OffsetDateTime>, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE status = 'waiting'),
                min(created_at) FILTER (WHERE status = 'waiting'),
                count(*) FILTER (WHERE status = 'approved'),
                count(*) FILTER (WHERE status = 'declined'),
                count(*) FILTER (WHERE created_at > now() - interval '30 days'),
                count(*) FILTER (WHERE status = 'approved' AND decided_at > now() - interval '30 days')
           FROM identity.access_requests",
    )
    .fetch_one(&s.db)
    .await?;

    let mut latest: Vec<Happening> = Vec::new();
    let asked: Vec<RequestRow> =
        sqlx::query_as(
            "SELECT name, company, status, decided_by, decided_at, created_at
               FROM identity.access_requests ORDER BY greatest(created_at, decided_at) DESC NULLS LAST
              LIMIT 6",
        )
        .fetch_all(&s.db)
        .await?;
    for (name, company, status, by, decided_at, created_at) in asked {
        match (status.as_str(), decided_at) {
            ("approved", Some(at)) => latest.push(Happening {
                kind: "approved",
                text: format!("{name} was let in"),
                detail: by.map(|b| format!("by {}", b.split('@').next().unwrap_or(&b))),
                at,
            }),
            ("declined", Some(at)) => latest.push(Happening {
                kind: "declined",
                text: format!("{name} was declined"),
                detail: by.map(|b| format!("by {}", b.split('@').next().unwrap_or(&b))),
                at,
            }),
            _ => latest.push(Happening {
                kind: "asked",
                text: format!("{name} asked for early access"),
                detail: (!company.is_empty()).then_some(company),
                at: created_at,
            }),
        }
    }
    let made: Vec<(String, OffsetDateTime)> = sqlx::query_as(
        "SELECT name, created_at FROM identity.orgs
          WHERE created_at > now() - interval '30 days' ORDER BY created_at DESC LIMIT 4",
    )
    .fetch_all(&s.db)
    .await?;
    for (name, at) in made {
        latest.push(Happening {
            kind: "team",
            text: format!("{name} made its team"),
            detail: None,
            at,
        });
    }
    latest.sort_by_key(|h| std::cmp::Reverse(h.at));
    latest.truncate(6);

    Ok(Json(Summary {
        teams,
        unowned,
        people: People {
            total: people.0,
            active_7d: people.1,
            new_30d: people.2,
            super_admins: people.3,
        },
        early_access: EarlyAccess {
            waiting: early.0,
            oldest_waiting_at: early.1,
            approved: early.2,
            declined: early.3,
            asked_30d: early.4,
            approved_30d: early.5,
        },
        latest,
        files_counted_at,
    }))
}
