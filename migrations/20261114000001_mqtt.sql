-- floord's MQTT broker (in place of EMQX): retained messages, kept across restarts.
CREATE SCHEMA IF NOT EXISTS mqtt;

CREATE TABLE mqtt.retained (
    topic      text PRIMARY KEY,
    payload    bytea NOT NULL,
    qos        smallint NOT NULL DEFAULT 0 CHECK (qos IN (0, 1)),
    updated_at timestamptz NOT NULL DEFAULT now()
);
