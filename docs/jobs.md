# Job queues and cron

Every project can queue background work in Floor and run it with its own workers. Floor keeps
the jobs in Postgres, hands each one to exactly one worker at a time, retries failures with
backoff, and runs cron schedules that add jobs on time. This replaces per-product scheduler
sidecars (street-lights' `scheduler`) and in-process timers that stop when a container restarts.

Workers are ordinary product backends calling Floor's HTTP API with an operator token or one of
the project's service tokens (see [data.md](data.md#fetching-credentials-from-a-product-backend)).
`floor jobs work <project> <queue>` runs the whole worker loop and is a reference
implementation ([the CLI's jobs.rs](../crates/floor/src/bin/floor/jobs.rs), `work`).

## Adding jobs

```http
POST {floor}/v1/projects/sl/queues/schedules/jobs
{ "payload": { "pole": "SL-0142", "dim": 40 },
  "delay_secs": 30,          // optional: not before 30 s from now
  "max_attempts": 5,         // optional, 1-50, default 5
  "dedupe_key": "SL-0142" }  // optional
```

`201` with `{ "job": {…}, "created": true }`. While a job with the same `dedupe_key` is waiting
or running in that queue, enqueueing again returns that job with `created: false` (`200`)
instead of adding a second one. Payloads are any JSON up to 256 KiB; put larger data in KV or
blob storage and pass its key.

Queue names are 1-64 chars of `a-z 0-9 . _ -` and need no setup: a queue exists once it has a
job.

## The worker loop

```http
POST {floor}/v1/projects/sl/queues/schedules/claim
{ "limit": 1, "lease_secs": 60, "wait_secs": 20 }
```

```json
[{ "id": "…", "queue": "schedules", "payload": {…}, "attempt": 1, "max_attempts": 5,
   "lease_token": "…", "lease_until": "…" }]
```

- With `wait_secs` (up to 20) the call waits for a job instead of returning `[]` straight away,
  so an idle worker makes one request every 20 s and still starts within moments of a new job.
- Jobs come out oldest first. Each claimed job is the worker's until `lease_until`; no other
  worker gets it in the meantime.
- Then report back with the `lease_token`:

```http
POST {floor}/v1/projects/sl/jobs/{id}/complete   { "lease_token": "…" }
POST {floor}/v1/projects/sl/jobs/{id}/fail       { "lease_token": "…", "error": "pole offline",
                                                   "retry_in_secs": 300 }   // optional
POST {floor}/v1/projects/sl/jobs/{id}/extend     { "lease_token": "…", "lease_secs": 300 }
```

- **Failures** go back to the queue after 10 s, 20 s, 40 s … (capped at an hour, with jitter),
  or after `retry_in_secs`. On the last attempt the job becomes `failed`.
- **Long jobs** call `extend` before the lease runs out (a heartbeat).
- **A worker that dies or hangs** stops extending; within seconds of `lease_until` the job goes
  back to the queue (or fails, on its last attempt), and the next worker gets it. If the first
  worker answers later, Floor refuses its `lease_token` with `409`, so a job is never completed
  by a worker that lost it. Make job handlers safe to run twice.

## Inspecting and fixing

```http
GET    {floor}/v1/projects/sl/queues                                   # counts per queue
GET    {floor}/v1/projects/sl/queues/ota/jobs?state=failed&limit=50
GET    {floor}/v1/projects/sl/jobs/{id}
POST   {floor}/v1/projects/sl/jobs/{id}/retry                          # failed → waiting, fresh attempts
DELETE {floor}/v1/projects/sl/jobs/{id}
```

Done jobs are kept 7 days and failed jobs 30, then removed. A project's **Data › Queues and
schedules** page shows its queues and schedules, and a queue's **Jobs** button lists jobs by
state with retry and delete. **Floor itself › Jobs** shows Floor's own jobs and every project's
queues.

## Cron

A schedule adds a job to one of the project's queues at each scheduled time:

```http
PUT {floor}/v1/projects/sl/cron/schedules.sweep
{ "schedule": "* * * * *", "timezone": "Asia/Karachi",
  "queue": "schedules", "payload": { "kind": "sweep" }, "enabled": true }
```

- `schedule` is five-field cron (`minute hour day month weekday`): `*/5 * * * *`,
  `15 2 * * *` (daily 02:15), `0 8 * * MON-FRI`, or `@hourly` / `@daily`.
- It is read in `timezone` (an IANA name), so `15 2 * * *` means 02:15 in Pakistan here. Left
  out, that's the project's own zone (`PATCH /v1/projects/sl {"timezone": "Europe/Berlin"}`,
  UTC until it's set), and the schedule moves when that changes: `follows_project` is `true`.
- Each run's job has `source: "cron:<name>"`. One job per scheduled time, even with several
  floord instances. If floord was down at a scheduled time, that run happens once when it comes
  back; older misses are skipped.
- `"enabled": false` pauses it. `POST …/cron/<name>/run` enqueues its job right away without
  touching the schedule. `DELETE …/cron/<name>` removes it (jobs already queued stay).

```bash
floor cron set sl schedules.sweep --schedule '* * * * *' --queue schedules --payload '{"kind":"sweep"}'
floor cron list                  # every schedule, plus Floor's own background tasks
floor cron pause sl schedules.sweep
floor cron run sl schedules.sweep
floor jobs work sl schedules     # a worker that prints and completes jobs
floor jobs queues
floor jobs list sl ota --state failed
floor jobs retry sl <job id>
```

## Floor's own tasks

`floor cron list` and the console's Cron card also show Floor's background tasks, each with
its last run, duration and outcome: `kv.expire` (every 5 min), `blob.usage` (every 15 min),
`blob.lifecycle` (hourly), `cache.users` (every minute) and `jobs.retention` (hourly).
