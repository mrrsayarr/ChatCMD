-- Persistent operational telemetry. Correlation only: no task foreign key so
-- diagnostics survive task deletion, and no raw arguments/content/secrets.
CREATE TABLE telemetry_events (
    event_id TEXT PRIMARY KEY NOT NULL,
    occurred_at_ms INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('tool_call','diagnostic')),
    severity TEXT NOT NULL CHECK (severity IN ('info','warning','error','critical')),
    component TEXT NOT NULL CHECK(length(component) BETWEEN 1 AND 64),
    operation TEXT NOT NULL CHECK(length(operation) BETWEEN 1 AND 128),
    tool_name TEXT,
    category TEXT,
    error_code TEXT,
    outcome TEXT NOT NULL,
    duration_ms INTEGER CHECK (duration_ms IS NULL OR duration_ms >= 0),
    task_id TEXT,
    turn_id TEXT,
    request_id TEXT,
    agent_id TEXT,
    execution_route TEXT,
    retryable INTEGER CHECK (retryable IS NULL OR retryable IN (0,1)),
    origin TEXT NOT NULL DEFAULT 'server',
    message TEXT,
    details_json TEXT,
    provenance TEXT NOT NULL DEFAULT 'measured',
    schema_version INTEGER NOT NULL DEFAULT 1
) STRICT;

CREATE INDEX idx_telemetry_events_time ON telemetry_events(occurred_at_ms);
CREATE INDEX idx_telemetry_events_kind_time ON telemetry_events(kind, occurred_at_ms);
CREATE INDEX idx_telemetry_events_severity_time ON telemetry_events(severity, occurred_at_ms);
CREATE INDEX idx_telemetry_events_category_time ON telemetry_events(category, occurred_at_ms);
CREATE INDEX idx_telemetry_events_tool_time ON telemetry_events(tool_name, occurred_at_ms);
CREATE INDEX idx_telemetry_events_task_time ON telemetry_events(task_id, occurred_at_ms);

UPDATE schema_version SET version = 27 WHERE singleton_id = 1;
UPDATE app_metadata SET value = '27' WHERE key = 'schema_version';
