CREATE TABLE anki_kanji_maturity (
    user_id uuid NOT NULL REFERENCES accounts ON DELETE CASCADE,
    collection_id uuid NOT NULL,
    language text NOT NULL,
    intervals jsonb NOT NULL,
    PRIMARY KEY (user_id, collection_id, language)
);

CREATE TABLE metric_schedules (
    id uuid PRIMARY KEY,
    user_id uuid NOT NULL REFERENCES accounts ON DELETE CASCADE,
    metric text NOT NULL,
    amount numeric(16,6) NOT NULL,
    language text NOT NULL,
    note text NOT NULL,
    start_date date NOT NULL,
    local_time time NOT NULL,
    timezone text NOT NULL,
    recurrence jsonb NOT NULL,
    last_date date,
    next_date date NOT NULL,
    next_run timestamptz NOT NULL,
    enabled boolean NOT NULL DEFAULT true,
    FOREIGN KEY (user_id, metric) REFERENCES metrics (user_id, key) ON DELETE CASCADE
);

CREATE INDEX metric_schedules_due ON metric_schedules (next_run) WHERE enabled;
CREATE INDEX metric_schedules_user ON metric_schedules (user_id);

-- The server cannot create encrypted entries without the account's log key.
CREATE FUNCTION pause_private_metric_schedules() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    UPDATE metric_schedules SET enabled = false WHERE user_id = NEW.id AND enabled;
    RETURN NEW;
END;
$$;

CREATE TRIGGER pause_private_metric_schedules
AFTER UPDATE OF private_logs_enabled ON accounts FOR EACH ROW
WHEN (NEW.private_logs_enabled AND NOT OLD.private_logs_enabled)
EXECUTE FUNCTION pause_private_metric_schedules();
