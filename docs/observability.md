# Observability, alerts and the audit log

The console's **Watch** pages read logs and alerts through floord: under Floor itself for
everything, and on each project's pages for that project only. **Floor itself › Server** shows
the metrics, and **Settings** and **Audit log** show how Floor is set up and every change made
through the API. The parts:

- **Logs** are the system journal's. Everything on a server logs there: floord, the apps,
  Postgres and Valkey (over syslog), MediaMTX, and Podman's
  containers. floord reads the journal with `journalctl` when the console asks, so no log
  store or agent runs. journald keeps 1 GB and 14 days at most
  ([server.md](server.md#logs)). A laptop without a journal shows no logs.
- **Metrics** are floord's own. Every 30 s it samples:
  - its counters (API, gateway, MQTT, AI);
  - the platform's state: device last-seen times, WhatsApp number sessions, camera bitrates, the last good backup;
  - the machine, from `/proc` and the cgroup tree: CPU, memory, disk, network, and each
    systemd service's memory and CPU.

  It writes them to its own database as one row per sampling, kept 7 days
  (`[observability] metrics_days`). Queries are PromQL, evaluated inside floord
  ([what's supported](#promql)). So no VictoriaMetrics, Prometheus or node exporter runs.
- **Alerts** are rules over those metrics, evaluated every 30 s. They are sent through Floor's
  own messaging and webhooks.
- **The audit log** records every change made in the console, the CLI, the API or an AI tool over
  MCP, for two years. It also records package publishes and yanks (with the GitHub repository for
  trusted publishers), sign-ins with the email used, and AI tools registering themselves. Token
  refreshes and the data plane (KV, queues, blob URLs, realtime) aren't in it; product users'
  sign-ins are in each project's Auth events.

## Logs

```http
GET /v1/admin/logs?query="timed out" source:floord.webhooks&project=sl&levels=warn,error&minutes=60&limit=200
GET /v1/admin/logs/hits?query=…&minutes=60     # counts over time by level, and per source and level
GET /v1/projects/{slug}/logs?query=…     # one project's lines (its team may read them)
GET /v1/projects/{slug}/logs/hits?…
```

- **In a terminal:** `floor logs sl 'timed out' --level error --since 6h --follow`.
- **Queries** are terms, and every one must match:
  - `timeout` or `"timed out"`: the message contains it (in any case);
  - `field:value`: a field equals it (in any case). The fields are `level`, `source`, `unit`,
    `container`, and any field of a JSON line, such as `project` or `request_id`. `value*`
    matches the start, and `field:*` matches any line that has the field;
  - `-term`: leaves out the lines a term matches.
- **`project`** keeps one project's lines: floord's lines about it, and everything its own apps
  print (each under the app's name). The console sets it on a project's pages.
- **Reading is bounded.** A request reads at most 200,000 journal entries. The list reads newest
  first and stops once it has its lines. The counts read the whole range, so the console
  refreshes them less often for longer ranges.
- **Every line has a `source` and usually a `level`:**
  - `floord.<module>` for floord itself (`floord.webhooks`, `floord.http`);
  - the service's name for containers (`garage`, `mediamtx`, `postgres`).
- **Levels** are `error`, `warn`, `info` or `debug`. A service's level comes from its JSON, or
  the first level word in a plain-text line, or (from the journal) its priority.

## Metrics

```http
GET /v1/admin/metrics/query_range?query=sum(rate(floor_http_requests_total[5m]))&minutes=360
GET /v1/admin/metrics/query?query=floor_devices
```

Both answer in the Prometheus API's shape. A range has at most 2,000 points and reaches back as
far as the metrics are kept. Floor's own series:

| Metric | Labels | What |
|---|---|---|
| `floor_http_requests_total` | method, route, status | The API |
| `floor_http_request_duration_seconds` | route | The API's latency (a histogram) |
| `floor_gateway_requests_total`, `floor_gateway_request_duration_seconds` | | The gateway |
| `floor_ai_requests_total`, `floor_ai_tokens_total` | | AI |
| `floor_device_last_seen_timestamp_seconds` | project, device, kind | When an approved device last sent anything, later by any time floord was away since (below) |
| `floor_devices` | project, state (`online`/`offline`) | Approved devices |
| `floor_whatsapp_number_connected` | project, number, label, status | 1 while a linked WhatsApp number ([whatsapp.md](whatsapp.md)) has its session |
| `floor_camera_bitrate_kbps` | project, camera | Publishing cameras |
| `floor_cameras` | project, status | Cameras by status |
| `floor_backup_last_success_timestamp_seconds` | | The newest finished backup |
| `floor_backup_wal_failing` | | 1 while Postgres can't send its change log (WAL) to the backups |
| `floor_files_backup_failing` | | 1 while the copy of the projects' files off the server fails or is overdue; absent when they aren't copied |
| `floor_service_memory_bytes`, `floor_service_cpu_seconds_total` | service | Each systemd service (`floord`, `postgresql@17-main`, `mediamtx`, …) |
| `node_cpu_seconds_total` | cpu, mode | The machine's CPU, as the node exporter names it |
| `node_memory_MemTotal_bytes`, `node_memory_MemAvailable_bytes`, `node_memory_Swap*_bytes` | | Memory |
| `node_filesystem_size_bytes`, `node_filesystem_avail_bytes` | device, mountpoint, fstype | ext4, xfs, btrfs and vfat disks |
| `node_network_receive_bytes_total`, `node_network_transmit_bytes_total` | device | Every interface but loopback and containers' |
| `node_load1`, `node_load5`, `node_load15` | | Load |

**Last seen** counts only what a device sends: not floord's own messages to it (desired config,
commands, release offers), and not retained messages replayed when the bridge reconnects.

The machine's series exist only on Linux; on a laptop the charts that need them stay empty.

### PromQL

floord evaluates the part of PromQL that charts and alert rules need:
- **Selectors:** `=`, `!=`, `=~`, `!~` matchers, and ranges such as `[5m]`. An instant
  selector takes a series' latest sample from the last 5 minutes.
- **Operators:** `+ - * / % ^`, comparisons (with `bool`), and `and`, `or`, `unless`. They work
  between numbers and vectors, one-to-one, with `on(...)` or `ignoring(...)`.
- **Aggregations:** `sum`, `avg`, `min`, `max`, `count`, `topk`, `bottomk`, with `by` or
  `without`.
- **Functions:** `rate`, `irate`, `increase`, `delta`, `idelta`, `*_over_time` (avg, min, max,
  sum, count, last), `histogram_quantile`, `time`, `abs`, `ceil`, `floor`, `round`,
  `clamp_min`, `clamp_max`, `scalar`, `vector`, `absent`.

Not supported: `offset`, `@`, subqueries, `group_left`/`group_right` and label functions. A
query using them is refused as not valid (`422`).

## Alerts

A rule is a PromQL query. **Every series it returns is an alert.**

1. **Pending:** the series matches, and stays pending until it has matched for the rule's
   `for_minutes`.
2. **Firing:** the alert has matched long enough, and is announced.
3. **Resolved:** the series stopped matching.

If the metrics can't be read (the database is down), nothing changes until they can: no false
fires, no false resolves. Rules that ship with Floor (turn them off; they can't be deleted):

| Rule | Query | For | Severity |
|---|---|---|---|
| WhatsApp number disconnected | `floor_whatsapp_number_connected == 0` | 5 min | critical |
| Device offline | `time() - floor_device_last_seen_timestamp_seconds > 900` | | warning |
| Camera bitrate low | `floor_camera_bitrate_kbps < 300` | 10 min | warning |
| API slow | p99 of `floor_http_request_duration_seconds` > 80 ms | 10 min | warning |
| Disk filling | the fullest ext4/xfs/btrfs disk > 80% | | critical |
| Backup missed | no finished backup in 26 hours | | critical |
| Backups not shipping | Postgres can't send its change log to the backups | 10 min | critical |
| Files not backed up | `floor_files_backup_failing == 1`: the hourly copy of the projects' files keeps failing | 130 min | critical |
| Certificate failing | `floor_certificate_failing == 1`: a hostname that points here can't get or renew its certificate | 30 min | critical |
| Domain not pointing at Floor | `floor_domain_away == 1`: a [customer's own domain](gateway.md#customers-own-domains) points elsewhere | 60 min | warning |

- **Messages:** `summary` fills `{{label}}` from the series' labels, plus `{{value}}` and
  `{{value_pct}}`.
- **Who hears about it:** when an alert fires or resolves, Floor:
  - messages the ops recipients (rules with `notify_ops`) through the `[alerts]` project's
    SMS and email providers, with email for critical alerts only by default;
  - sends `alert.fired` / `alert.resolved` webhooks to the project in the series' `project`
    label (rules with `notify_webhook`).
- **After an update or an outage of Floor itself:** no device could report while floord was
  stopped, so that time doesn't count as silence. A device it heard from just before gets the
  rule's usual 15 minutes to come back, and one that was already offline stays offline. A
  sampling more than 2 minutes after the one before it is how floord knows it was away.
- **Acknowledge and silence:** acknowledging records who is on it. Silencing (1 minute to 1 week)
  stops the messages but still shows the alert.

```http
GET    /v1/admin/alerts                        # active, resolved today, rules, recipients
PUT    /v1/admin/alerts/rules/{name}           # create or change; the query is tried first
DELETE /v1/admin/alerts/rules/{name}
POST   /v1/admin/alerts/{id}/acknowledge
POST   /v1/admin/alerts/{id}/silence           {"minutes": 60}
GET    /v1/projects/{slug}/alerts        # its alerts and the rules, without the recipients
                                         # `recent` lists the newest 50 of `recent_total`
```

If Floor itself is down, nothing inside it can say so: point an outside uptime check at
`/readyz`.

## The audit log

- **What's recorded:** every request that changes something (not GETs): who made it, the
  action, the target, the project, the client (console, CLI, API) and address, and whether it
  worked. A refusal keeps its error message.
- **What's never recorded:** request bodies, so passwords, secrets and message text never land
  here.
- **What's left out:** high-volume calls that aren't changes, with their own logs elsewhere:
  - viewer lease renewals;
  - calls into AI;
  - message sends;
  - KV writes;
  - device token refreshes.

```http
GET /v1/admin/audit?q=rollout&actor=ali@example.com&project=sl&result=refused&since=2026-11-01T00:00:00Z&limit=200&before=<id>
GET /v1/admin/audit/actors
```

Actions read like the route: `releases.rollout.pause`, `workers.set`, `signing-keys.delete`,
`auth.login`.

## Settings

`GET /v1/admin/settings` covers:
- the version, uptime, server and database;
- the services Floor reaches (blob storage, backups, email relay, MediaMTX, AI) and
  whether they answer, and whether metrics are being sampled and logs can be read;
- the token signing keys;
- the operators.

**The bootstrap admin token** (`security.admin_token`) can be turned off once people sign in with
accounts:

```http
PUT /v1/admin/settings/admin-token   {"enabled": false}
```

- **Who can turn it off:** only a signed-in operator, which proves their own account works. Floor
  also refuses while no operator can sign in with a password.
- **While it's off:** the token is refused with a message saying so.
- **Turning it back on:** an operator does it from Settings.
- **If every operator is locked out:**

  ```sql
  DELETE FROM ops.settings WHERE key = 'admin_token_enabled';
  ```

  then restart floord.

## Configuration

```toml
[observability]
metrics_days = 7                       # 1 to 90

[alerts]
project = "ops"                        # its SMS and email providers send alerts
sms_to = ["+923335550188"]
email_to = ["ops@example.com"]
email_critical_only = true
every = "30s"
```

## Not built yet

- **Alerts from logs.** Rules match metrics, so a log pattern needs a metric first.
- **Per-person routing:** an on-call rota, escalation, and quiet hours for alerts.
- **Scoped API tokens** in Settings. Products use service clients; operators use accounts.
- **Rotating the signing key and master key** from the console.
