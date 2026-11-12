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

Up to 20,000 rows per rule wait in memory; beyond that new rows are dropped and counted as
rejected, so a slow database can't exhaust floord's memory. Messages that arrive while floord is
restarting are not written (MQTT doesn't keep them for floord); devices that must never lose a
reading should buffer and resend, or publish with QoS 1 to a persistent session (a later phase).
