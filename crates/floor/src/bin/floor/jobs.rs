//! `floor jobs` and `floor cron`: each project's queues and schedules, plus `floor jobs work`, a
//! stand-in worker that runs the real claim/complete loop (a reference for product workers).

use anyhow::Context;
use clap::Subcommand;
use floor::api::{
    Claim, ClaimedJob, CronEntry, CronOverview, Enqueue, Enqueued, FailJob, Job, Lease, PutCron,
    QueueStats,
};
use reqwest::Method;
use time::format_description::well_known::Rfc3339;

use crate::client::{Client, OfProject};
use crate::{print_json, print_table};

#[derive(Subcommand)]
pub enum JobsCmd {
    /// Every queue with jobs (or one project's).
    Queues {
        #[command(flatten)]
        project: OfProject,
    },
    /// Add a job.
    Enqueue {
        project: String,
        queue: String,
        /// JSON payload.
        #[arg(long, default_value = "{}")]
        payload: String,
        /// Seconds before it may run.
        #[arg(long)]
        delay: Option<u64>,
        #[arg(long)]
        max_attempts: Option<i32>,
        #[arg(long)]
        dedupe_key: Option<String>,
    },
    /// Jobs in a queue, newest first.
    List {
        project: String,
        queue: String,
        /// waiting, running, done or failed.
        #[arg(long)]
        state: Option<String>,
        #[arg(long, default_value_t = 50)]
        limit: i64,
    },
    /// One job: its payload, attempts and last error.
    Show { project: String, id: String },
    /// Put a failed job back in its queue with fresh attempts.
    Retry { project: String, id: String },
    /// Remove a job from its queue.
    Delete { project: String, id: String },
    /// Act as a worker: claim jobs, print them, complete them. Stop with Ctrl-C.
    Work {
        project: String,
        queue: String,
        /// Fail every job with this message instead (to see retries).
        #[arg(long)]
        fail: Option<String>,
        /// Stop after this many jobs.
        #[arg(long)]
        count: Option<usize>,
    },
}

#[derive(Subcommand)]
pub enum CronCmd {
    /// Every schedule and Floor's own tasks (or one project's schedules).
    List {
        #[command(flatten)]
        project: OfProject,
    },
    /// Create or replace a schedule that enqueues a job each time it fires.
    Set {
        project: String,
        name: String,
        /// Five-field cron, e.g. '*/5 * * * *', '15 2 * * *', @hourly.
        #[arg(long)]
        schedule: String,
        #[arg(long)]
        queue: String,
        #[arg(long, default_value = "{}")]
        payload: String,
        /// IANA zone, e.g. Europe/Berlin (default: the project's).
        #[arg(long)]
        timezone: Option<String>,
        /// Save it paused.
        #[arg(long)]
        paused: bool,
    },
    /// Stop a schedule from firing, and keep it.
    Pause { project: String, name: String },
    /// Let a paused schedule fire again.
    Resume { project: String, name: String },
    /// Enqueue its job now, without changing the schedule.
    Run { project: String, name: String },
    /// Remove a schedule. Jobs it already queued stay.
    Delete { project: String, name: String },
}

fn when(t: Option<time::OffsetDateTime>) -> String {
    t.and_then(|t| t.format(&Rfc3339).ok())
        .unwrap_or_else(|| "—".into())
}

fn state(j: &Job) -> String {
    format!("{:?}", j.state).to_lowercase()
}

fn show_job(j: &Job, json: bool) -> anyhow::Result<()> {
    if json {
        return print_json(j);
    }
    println!("Job       {}", j.id);
    println!("Queue     {}/{}", j.project, j.queue);
    println!(
        "State     {} (attempt {} of {})",
        state(j),
        j.attempts,
        j.max_attempts
    );
    println!("Run at    {}", when(Some(j.run_at)));
    println!("Source    {}", j.source);
    if let Some(e) = &j.last_error {
        println!("Error     {e}");
    }
    println!("Payload   {}", serde_json::to_string(&j.payload)?);
    Ok(())
}

fn payload(s: &str) -> anyhow::Result<serde_json::Value> {
    serde_json::from_str(s).context("--payload must be JSON, e.g. '{\"pole\":\"SL-0142\"}'")
}

pub async fn jobs(client: &Client, cmd: JobsCmd, json: bool) -> anyhow::Result<()> {
    match cmd {
        JobsCmd::Queues { project } => {
            let list: Vec<QueueStats> = client
                .rows(project.slug(), "/v1/admin/queues", "queues")
                .await?;
            if json {
                return print_json(&list);
            }
            let rows: Vec<[String; 6]> = list
                .iter()
                .map(|q| {
                    [
                        format!("{}/{}", q.project, q.queue),
                        match q.oldest_waiting_secs {
                            Some(s) => format!("{} (oldest {s}s)", q.waiting),
                            None => q.waiting.to_string(),
                        },
                        q.scheduled.to_string(),
                        q.running.to_string(),
                        q.done_24h.to_string(),
                        q.failed.to_string(),
                    ]
                })
                .collect();
            print_table(
                [
                    "QUEUE",
                    "WAITING",
                    "SCHEDULED",
                    "RUNNING",
                    "DONE 24H",
                    "FAILED",
                ],
                &rows,
            );
        }
        JobsCmd::Enqueue {
            project,
            queue,
            payload: p,
            delay,
            max_attempts,
            dedupe_key,
        } => {
            let e: Enqueued = client
                .call(
                    Method::POST,
                    &format!("/v1/projects/{project}/queues/{queue}/jobs"),
                    &Enqueue {
                        payload: payload(&p)?,
                        delay_secs: delay,
                        max_attempts,
                        dedupe_key,
                    },
                )
                .await?;
            if json {
                return print_json(&e);
            }
            if e.created {
                println!("Queued {}", e.job.id);
            } else {
                println!("Already queued as {} (same dedupe key)", e.job.id);
            }
        }
        JobsCmd::List {
            project,
            queue,
            state: st,
            limit,
        } => {
            let mut path = format!("/v1/projects/{project}/queues/{queue}/jobs?limit={limit}");
            if let Some(s) = st {
                path.push_str(&format!("&state={s}"));
            }
            let list: Vec<Job> = client.get(&path).await?;
            if json {
                return print_json(&list);
            }
            let rows: Vec<[String; 5]> = list
                .iter()
                .map(|j| {
                    [
                        j.id.to_string(),
                        state(j),
                        format!("{}/{}", j.attempts, j.max_attempts),
                        j.source.clone(),
                        j.last_error.clone().unwrap_or_default(),
                    ]
                })
                .collect();
            print_table(["JOB", "STATE", "ATTEMPTS", "SOURCE", "LAST ERROR"], &rows);
        }
        JobsCmd::Show { project, id } => {
            let j: Job = client
                .get(&format!("/v1/projects/{project}/jobs/{id}"))
                .await?;
            show_job(&j, json)?;
        }
        JobsCmd::Retry { project, id } => {
            let j: Job = client
                .post_empty(&format!("/v1/projects/{project}/jobs/{id}/retry"))
                .await?;
            show_job(&j, json)?;
        }
        JobsCmd::Delete { project, id } => {
            client
                .no_content::<()>(
                    Method::DELETE,
                    &format!("/v1/projects/{project}/jobs/{id}"),
                    None,
                )
                .await?;
            println!("Deleted {id}");
        }
        JobsCmd::Work {
            project,
            queue,
            fail,
            count,
        } => work(client, &project, &queue, fail.as_deref(), count).await?,
    }
    Ok(())
}

/// The loop every product worker runs: long-poll for a job, do it, report back.
async fn work(
    client: &Client,
    project: &str,
    queue: &str,
    fail: Option<&str>,
    count: Option<usize>,
) -> anyhow::Result<()> {
    eprintln!("Working {project}/{queue}; Ctrl-C to stop");
    let mut handled = 0;
    while count.is_none_or(|c| handled < c) {
        let jobs: Vec<ClaimedJob> = client
            .call(
                Method::POST,
                &format!("/v1/projects/{project}/queues/{queue}/claim"),
                &Claim {
                    limit: Some(1),
                    lease_secs: Some(60),
                    wait_secs: Some(20),
                },
            )
            .await?;
        for job in jobs {
            println!(
                "{} attempt {}/{}: {}",
                job.id,
                job.attempt,
                job.max_attempts,
                serde_json::to_string(&job.payload)?
            );
            let base = format!("/v1/projects/{project}/jobs/{}", job.id);
            let done: Job = match fail {
                Some(msg) => {
                    client
                        .call(
                            Method::POST,
                            &format!("{base}/fail"),
                            &FailJob {
                                lease_token: job.lease_token,
                                error: msg.to_owned(),
                                retry_in_secs: None,
                            },
                        )
                        .await?
                }
                None => {
                    client
                        .call(
                            Method::POST,
                            &format!("{base}/complete"),
                            &Lease {
                                lease_token: job.lease_token,
                                lease_secs: None,
                            },
                        )
                        .await?
                }
            };
            println!("  -> {}", state(&done));
            handled += 1;
        }
    }
    Ok(())
}

fn show_cron(c: &CronEntry, json: bool) -> anyhow::Result<()> {
    if json {
        return print_json(c);
    }
    println!("Schedule  {}/{}", c.project, c.name);
    println!("When      {} ({})", c.schedule, c.timezone);
    println!("Queue     {}", c.queue);
    println!("Status    {}", if c.enabled { "on" } else { "paused" });
    println!("Next run  {}", when(c.next_run_at));
    println!("Last run  {}", when(c.last_run_at));
    Ok(())
}

pub async fn cron(client: &Client, cmd: CronCmd, json: bool) -> anyhow::Result<()> {
    let path = |p: &str, n: &str| format!("/v1/projects/{p}/cron/{n}");
    match cmd {
        CronCmd::List { project } => {
            let all: Option<CronOverview> = match project.slug() {
                Some(_) => None,
                None => client.wide("/v1/admin/cron").await?,
            };
            let (entries, platform) = match all {
                Some(o) => {
                    if json {
                        return print_json(&o);
                    }
                    (o.entries, o.platform)
                }
                // Floor's own tasks are its super admins' business.
                None => (
                    match project.slug() {
                        Some(p) => client.get(&format!("/v1/projects/{p}/cron")).await?,
                        None => client
                            .each_project::<Vec<CronEntry>>("cron")
                            .await?
                            .into_iter()
                            .flatten()
                            .collect(),
                    },
                    vec![],
                ),
            };
            if json {
                return print_json(&entries);
            }
            let rows: Vec<[String; 5]> = entries
                .iter()
                .map(|c| {
                    [
                        format!("{}/{}", c.project, c.name),
                        format!("{} {}", c.schedule, c.timezone),
                        c.queue.clone(),
                        if c.enabled {
                            when(c.next_run_at)
                        } else {
                            "paused".into()
                        },
                        when(c.last_run_at),
                    ]
                })
                .collect();
            print_table(["SCHEDULE", "WHEN", "QUEUE", "NEXT RUN", "LAST RUN"], &rows);
            if !platform.is_empty() {
                println!();
                let rows: Vec<[String; 4]> = platform
                    .iter()
                    .map(|t| {
                        [
                            t.name.clone(),
                            t.every.clone(),
                            when(t.last_finished_at),
                            match t.ok {
                                Some(false) => {
                                    format!("FAILED: {}", t.note.clone().unwrap_or_default())
                                }
                                _ => t.note.clone().unwrap_or_default(),
                            },
                        ]
                    })
                    .collect();
                print_table(["PLATFORM TASK", "EVERY", "LAST RUN", "NOTE"], &rows);
            }
        }
        CronCmd::Set {
            project,
            name,
            schedule,
            queue,
            payload: p,
            timezone,
            paused,
        } => {
            let c: CronEntry = client
                .call(
                    Method::PUT,
                    &path(&project, &name),
                    &PutCron {
                        schedule,
                        timezone,
                        queue,
                        payload: payload(&p)?,
                        enabled: !paused,
                    },
                )
                .await?;
            show_cron(&c, json)?;
        }
        CronCmd::Pause {
            ref project,
            ref name,
        }
        | CronCmd::Resume {
            ref project,
            ref name,
        } => {
            let enabled = matches!(cmd, CronCmd::Resume { .. });
            let c: CronEntry = client.get(&path(project, name)).await?;
            let c: CronEntry = client
                .call(
                    Method::PUT,
                    &path(project, name),
                    &PutCron {
                        schedule: c.schedule,
                        timezone: (!c.follows_project).then_some(c.timezone),
                        queue: c.queue,
                        payload: c.payload,
                        enabled,
                    },
                )
                .await?;
            show_cron(&c, json)?;
        }
        CronCmd::Run { project, name } => {
            let e: Enqueued = client
                .post_empty(&format!("{}/run", path(&project, &name)))
                .await?;
            if json {
                return print_json(&e);
            }
            println!("Queued {} in {}/{}", e.job.id, project, e.job.queue);
        }
        CronCmd::Delete { project, name } => {
            client
                .no_content::<()>(Method::DELETE, &path(&project, &name), None)
                .await?;
            println!("Deleted {project}/{name}");
        }
    }
    Ok(())
}
