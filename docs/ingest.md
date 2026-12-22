# Telemetry ingest

Ingest rules write device messages straight into a project's own database, replacing each
product's MQTT-to-TimescaleDB worker (STS and street-lights run their own today).

A rule says: messages on this topic filter become rows in this table, filling these columns from
the JSON payload. Every row also gets:

- `time`: the payload's time field when the rule names one (epoch seconds, epoch milliseconds or
  RFC 3339), otherwise when Floor received the message;
- `device`: the topic's second level (`sl/SL-GW-0142/telemetry` → `SL-GW-0142`).

```bash
floor ingest set sl telemetry --topic 'sl/+/telemetry' --table readings \
  --column lux:double --column lamps_on:integer --column temp_c:double:sensors.temp \
  --time-field ts --retention-days 400
floor ingest test sl telemetry --topic sl/SL-GW-0142/telemetry \
  --payload '{"lux": 34.5, "lamps_on": 3, "sensors": {"temp": 41}, "ts": 1794476520}'
floor ingest list
```

The same over HTTP, for a product's backend (service token) or an operator:

```http
PUT {floor}/v1/projects/sl/ingest/telemetry
{ "topic": "sl/+/telemetry", "table": "readings",
  "columns": [ { "name": "lux", "type": "double" },
               { "name": "temp_c", "type": "double", "field": "sensors.temp" } ],
  "time_field": "ts", "retention_days": 400 }
```

`GET …/ingest`, `GET`/`DELETE …/ingest/<name>` and `POST …/ingest/<name>/test {"topic",
"payload"}` (the row a payload would become, without writing it) complete the API. The console
shows every rule under **Data → Databases & KV → Telemetry ingest**.

## The table

The project needs a database first (**Data → Create database**). When a rule is saved, Floor:

1. creates the table if it doesn't exist, **owned by the project's role**, with
   `time timestamptz NOT NULL`, `device text NOT NULL` and the rule's columns, plus an index on
   `(device, time DESC)`; for a table the product already has, it adds the columns that are
   missing (the table needs a `time` column);
2. makes it a **TimescaleDB hypertable** when the extension is installed in that database;
3. sets a **retention policy** (`retention_days`) that drops older rows (needs TimescaleDB).

Column types: `double`, `bigint`, `integer`, `boolean`, `text`, `jsonb`, `timestamptz`. Fields
are dotted paths into the payload (`sensors.temp`); a missing field, or one that doesn't fit its
type (`"lux": "dark"` for a double), becomes `NULL`. Strings that hold numbers are accepted
(`"34.5"`), and `"on"`/`"off"`/`1`/`0` count as booleans.

Deleting a rule stops the writes; the table and its rows stay.

## How it runs

floord's MQTT bridge (see [realtime.md](realtime.md)) hands every device message to ingest.
Matching rows wait in memory and are written once a second, one statement per rule. Each rule
counts the rows written and the messages it **rejected** (not JSON, not an object, or a failed
insert), with the last error, shown by `floor ingest list` and in the console.

Up to 20,000 rows (16 MiB) per rule wait in memory; beyond that new rows are dropped and counted
as rejected, so a slow database can't exhaust floord's memory.

**When the database is away.** If the project's database can't be reached (it's restarting, it
refuses connections, the network dropped), the rows keep waiting within that limit and are
written once it's back; the rule's last error reads `waiting for the database: …` meanwhile, and
nothing is counted as rejected. A row the table won't take (a column of the wrong type, a table
that's gone) is rejected straight away, as before.

**When floord restarts.** Nothing floord has already taken is lost:
- on a normal stop (`systemctl restart floord`, a deploy), floord closes the broker's
  connections first and then writes every row still waiting, before it exits;
- on start, it loads the rules before the broker takes a connection, so the messages devices send
  the moment they reconnect are written too.

What floord can't save:
- **readings sent while it's down.** The broker runs inside floord, so for those seconds there's
  nobody to receive them. Devices that must never lose one should keep it and send it again once
  connected: a QoS 1 publish that wasn't acknowledged is resent on reconnect by MQTT clients that
  use a persistent session (`clean_session = false`), and a reading kept in the device's own
  queue covers QoS 0;
- **the last second after a crash.** Rows wait up to a second before they're written, and QoS 1
  publishes are acknowledged before that (telemetry once it's in Floor's telemetry store, the
  rest when floord receives it), so a crash (not a normal stop) can lose about the last second's
  rows;
- **rows still waiting at a stop while the database is unreachable.** They're logged as not
  written.
