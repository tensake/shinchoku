CREATE TABLE accounts (
    id uuid PRIMARY KEY,
    username text NOT NULL UNIQUE,
    display_name text NOT NULL,
    password_hash text NOT NULL,
    is_admin boolean NOT NULL DEFAULT false,
    must_change_password boolean NOT NULL DEFAULT true,
    credential_version bigint NOT NULL DEFAULT 0,
    theme text NOT NULL DEFAULT 'system',
    language text NOT NULL DEFAULT 'ja',
    progress_preset text NOT NULL DEFAULT 'tenset',
    public_share boolean NOT NULL DEFAULT false,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE sessions (
    token_hash bytea PRIMARY KEY,
    user_id uuid NOT NULL REFERENCES accounts ON DELETE CASCADE,
    credential_version bigint NOT NULL,
    recovery boolean NOT NULL DEFAULT false,
    created_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz NOT NULL
);
CREATE INDEX sessions_user_id ON sessions (user_id);
CREATE INDEX sessions_expiry ON sessions (expires_at);

CREATE TABLE login_limits (
    address inet PRIMARY KEY,
    attempts timestamptz[] NOT NULL,
    expires_at timestamptz NOT NULL
);
CREATE INDEX login_limits_expiry ON login_limits (expires_at);

CREATE TABLE metrics (
    user_id uuid NOT NULL REFERENCES accounts ON DELETE CASCADE,
    key text NOT NULL,
    label text NOT NULL,
    unit text NOT NULL CHECK (unit IN ('count', 'hours', 'percentage')),
    kind text NOT NULL CHECK (kind IN ('standard', 'custom')),
    PRIMARY KEY (user_id, key)
);

CREATE TABLE events (
    id uuid PRIMARY KEY,
    user_id uuid NOT NULL REFERENCES accounts ON DELETE CASCADE,
    metric text NOT NULL,
    amount numeric(18, 6) NOT NULL CHECK (amount >= 0),
    source text NOT NULL,
    language text NOT NULL,
    occurred_at timestamptz NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    external_id text,
    metadata jsonb NOT NULL DEFAULT '{}',
    FOREIGN KEY (user_id, metric) REFERENCES metrics (user_id, key) ON DELETE CASCADE,
    UNIQUE (user_id, source, external_id)
);
CREATE INDEX events_recent ON events (user_id, occurred_at DESC, id DESC);
CREATE INDEX events_summary ON events (user_id, language, metric, occurred_at DESC, id DESC);
