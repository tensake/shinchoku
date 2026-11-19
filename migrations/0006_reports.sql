ALTER TABLE accounts ADD COLUMN leaderboard_opt_in boolean NOT NULL DEFAULT false;

CREATE INDEX events_leaderboard_period ON events (metric, language, occurred_at DESC, user_id);
CREATE INDEX telemetry_mined_period ON telemetry_events (language, occurred_at DESC, user_id)
    WHERE kind = 'term_mined';
