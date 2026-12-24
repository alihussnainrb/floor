-- Floor Connect shows a device's screen: live (`screen`), or one picture of it (`screenshot`).
ALTER TABLE devices.connect_sessions
    DROP CONSTRAINT connect_sessions_kind_check,
    ADD CONSTRAINT connect_sessions_kind_check
        CHECK (kind IN ('shell', 'command', 'logs', 'check', 'read', 'write', 'screen', 'screenshot'));
