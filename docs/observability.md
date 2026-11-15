# Observability, alerts and the audit log

The console's **Watch** pages read logs and alerts through floord: under Floor itself for
everything, and on each project's pages for that project only. **Floor itself › Server** shows
the metrics, and **Settings** and **Audit log** show how Floor is set up and every change made
through the API. The parts:

- **Logs** live in VictoriaLogs (14 days). floord ships its own and its workers' lines
  directly. On a server it also follows the system journal (`[observability] journal`), so the
  daemons' and containers' lines arrive with no log agent ([server.md](server.md#logs)). In
  development, Vector ships the compose containers' lines.
- **Metrics** live in VictoriaMetrics (30 days). It scrapes floord (its MQTT broker included), MediaMTX, Garage and
  node-exporter (the server's CPU, memory, disk and network). floord also exports the platform's
  state for alerts: device last-seen times, WhatsApp number sessions, camera bitrates, the last
  good backup.
- **Alerts** are rules over those metrics, evaluated every 30 s. They are sent through Floor's
  own messaging and webhooks.
- **The audit log** records every change made in the console, the CLI or the API, for two years.

Grafana is off by default: the console covers metrics, logs and alerts. For anything deeper,
start it in development with `docker compose --profile grafana up -d grafana` (its
dashboards come provisioned), and set `observability.grafana_url` to add a link in the
console.

## Logs

```http
GET /v1/logs?query=project:sl AND "timeout"&levels=warn,error&sources=floord.webhooks&minutes=60&limit=200
GET /v1/logs/hits?query=…&minutes=60     # counts over time by level, and per source and level
```

- **Queries** are [LogsQL](https://docs.victoriametrics.com/victorialogs/logsql/):
  - words match the message;
  - `field:value` matches a field;
  - terms join with `AND`, `OR` and `NOT`.
- **Every line has a `source` and usually a `level`:**
  - `floord.<module>` for floord itself (`floord.webhooks`, `floord.http`);
  - `worker <name>` for a worker's lines, with `project` and `worker` fields;
  - the service's name for containers (`openwa`, `mediamtx`, `postgres`).
- **Levels** are `error`, `warn`, `info` or `debug`. A service's level comes from its JSON, or
  the first level word in a plain-text line, or (from the journal) its priority.

## Metrics

```http
GET /v1/metrics/query_range?query=sum(rate(floor_http_requests_total[5m]))&minutes=360
GET /v1/metrics/query?query=floor_devices
```

Both pass PromQL to VictoriaMetrics. Floor's own series:

| Metric | Labels | What |
|---|---|---|
| `floor_http_requests_total`, `floor_http_request_duration_seconds` | method, route, status | The API |
| `floor_gateway_requests_total`, `floor_gateway_request_duration_seconds` | | The gateway |
| `floor_worker_invocations_total`, `floor_worker_duration_seconds` | | Workers |
| `floor_ai_requests_total`, `floor_ai_tokens_total` | | AI |
| `floor_device_last_seen_timestamp_seconds` | project, device, kind | When an approved device last sent anything |
| `floor_devices` | project, state (`online`/`offline`) | Approved devices |
| `floor_whatsapp_number_connected` | project, number, label, status | 1 while a linked number has its session |
| `floor_camera_bitrate_kbps` | project, camera | Publishing cameras |
| `floor_cameras` | project, status | Cameras by status |
| `floor_backup_last_success_timestamp_seconds` | | The newest finished backup |

**Last seen** counts only what a device sends: not floord's own messages to it (desired config,
commands, release offers), and not retained messages replayed when the bridge reconnects.

**Bandwidth:** on a server the node exporter runs on the host (127.0.0.1:9100), so the
Bandwidth chart counts the server's interfaces. In development it runs in a container and
counts only that container's.

## Alerts

A rule is a PromQL query. **Every series it returns is an alert.**

1. **Pending:** the series matches, and stays pending until it has matched for the rule's
   `for_minutes`.
2. **Firing:** the alert has matched long enough, and is announced.
3. **Resolved:** the series stopped matching.

If VictoriaMetrics doesn't answer, nothing changes until it's back: no false fires, no false
resolves. Rules that ship with Floor (turn them off; they can't be deleted):

| Rule | Query | For | Severity |
|---|---|---|---|
| WhatsApp number disconnected | `floor_whatsapp_number_connected == 0` | 5 min | critical |
| Device offline | `time() - floor_device_last_seen_timestamp_seconds > 900` | | warning |
| Camera bitrate low | `floor_camera_bitrate_kbps < 300` | 10 min | warning |
| API slow | p99 of `floor_http_request_duration_seconds` > 80 ms | 10 min | warning |
| Disk filling | the fullest ext4/xfs/btrfs disk > 80% | | critical |
| Backup missed | no finished backup in 26 hours | | critical |

- **Messages:** `summary` fills `{{label}}` from the series' labels, plus `{{value}}` and
  `{{value_pct}}`.
- **Who hears about it:** when an alert fires or resolves, Floor:
  - messages the ops recipients (rules with `notify_ops`) through the `[alerts]` project's
    WhatsApp numbers and email senders, with email for critical alerts only by default;
  - sends `alert.fired` / `alert.resolved` webhooks to the project in the series' `project`
    label (rules with `notify_webhook`).
- **Acknowledge and silence:** acknowledging records who is on it. Silencing (1 minute to 1 week)
  stops the messages but still shows the alert.

```http
GET    /v1/alerts                        # active, resolved today, rules, recipients
PUT    /v1/alerts/rules/{name}           # create or change; the query is tried first
DELETE /v1/alerts/rules/{name}
POST   /v1/alerts/{id}/acknowledge
POST   /v1/alerts/{id}/silence           {"minutes": 60}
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
  - calls into workers and AI;
  - message sends;
  - KV writes;
  - device token refreshes.

```http
GET /v1/audit?q=rollout&actor=ali@inlights.ai&project=sl&result=refused&since=2026-11-01T00:00:00Z&limit=200&before=<id>
GET /v1/audit/actors
```

Actions read like the route: `releases.rollout.pause`, `workers.set`, `signing-keys.delete`,
`auth.login`.

## Settings

`GET /v1/settings` covers:
- the version, uptime, server and database;
- the services Floor reaches (blob storage, backups, email relay, WhatsApp, MediaMTX,
  VictoriaMetrics, VictoriaLogs, AI) and whether they answer;
- the token signing keys;
- the operators.

**The bootstrap admin token** (`security.admin_token`) can be turned off once people sign in with
accounts:

```http
PUT /v1/settings/admin-token   {"enabled": false}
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
victoriametrics_url = "http://127.0.0.1:8428"
victorialogs_url = "http://127.0.0.1:9428"
ship_logs = true                       # floord's and workers' lines to VictoriaLogs
# grafana_url = "https://grafana.floor.inlights.ai"   # only when Grafana runs

[alerts]
project = "ops"                        # its WhatsApp numbers and email senders send alerts
whatsapp_to = ["+923335550188"]
email_to = ["ops@inlights.ai"]
email_critical_only = true
every = "30s"
```

## Not built yet

- **Alerts from logs.** Rules match metrics, so a log pattern needs a metric first.
- **Per-person routing:** an on-call rota, escalation, and quiet hours for alerts.
- **Scoped API tokens** in Settings. Products use service clients; operators use accounts.
- **Rotating the signing key and master key** from the console.
