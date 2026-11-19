ALTER TABLE accounts ADD COLUMN private_logs_enabled boolean NOT NULL DEFAULT false;

CREATE TABLE private_logs (
    id uuid PRIMARY KEY,
    user_id uuid NOT NULL REFERENCES accounts ON DELETE CASCADE,
    external_id text NOT NULL,
    nonce text NOT NULL,
    ciphertext text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (user_id, external_id)
);
CREATE INDEX private_logs_recent ON private_logs (user_id, created_at DESC, id DESC);
