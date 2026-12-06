CREATE TABLE client_sync_state (
    user_id uuid NOT NULL REFERENCES accounts ON DELETE CASCADE,
    client text NOT NULL,
    category text NOT NULL,
    revision bigint NOT NULL DEFAULT 0,
    payload jsonb NOT NULL DEFAULT '{}'::jsonb,
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, client, category)
);
