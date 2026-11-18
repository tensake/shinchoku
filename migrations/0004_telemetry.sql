CREATE TABLE telemetry_events (
    id uuid PRIMARY KEY,
    user_id uuid NOT NULL REFERENCES accounts ON DELETE CASCADE,
    client text NOT NULL,
    kind text NOT NULL,
    language text NOT NULL,
    occurred_at timestamptz NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    duration_ms bigint CHECK (duration_ms BETWEEN 0 AND 604800000),
    resource jsonb,
    term text,
    external_id text,
    metadata jsonb NOT NULL DEFAULT '{}',
    UNIQUE (user_id, client, external_id)
);
CREATE INDEX telemetry_recent ON telemetry_events (user_id, occurred_at DESC, id DESC);
CREATE INDEX telemetry_client_recent ON telemetry_events (user_id, client, occurred_at DESC, id DESC);
