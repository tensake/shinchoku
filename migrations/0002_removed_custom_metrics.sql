CREATE TABLE removed_custom_metrics (
    user_id uuid NOT NULL REFERENCES accounts ON DELETE CASCADE,
    key text NOT NULL,
    PRIMARY KEY (user_id, key)
);
