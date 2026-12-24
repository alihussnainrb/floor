-- Floor Connect beyond the shell: one command, the system's logs, a health check, and files.
-- Each is a session with its own row, so a project sees what was done, by whom, and by which AI
-- tool.
ALTER TABLE devices.connect_sessions
    DROP CONSTRAINT connect_sessions_kind_check,
    ADD CONSTRAINT connect_sessions_kind_check
        CHECK (kind IN ('shell', 'command', 'logs', 'check', 'read', 'write')),
    -- The command, or the file's path.
    ADD COLUMN what      text,
    ADD COLUMN exit_code integer,
    -- The AI tool that did it for `actor`, by name.
    ADD COLUMN ai_tool   text;

-- Whether AI tools may do more on a project's devices than read logs and the health check.
-- No row: they may not.
CREATE TABLE devices.connect_settings (
    project_id uuid PRIMARY KEY REFERENCES core.projects (id) ON DELETE CASCADE,
    ai_tools   boolean NOT NULL,
    changed_at timestamptz NOT NULL DEFAULT now(),
    changed_by text NOT NULL
);
