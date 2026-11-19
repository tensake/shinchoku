CREATE INDEX telemetry_miiru_episodes
    ON telemetry_events (user_id, (metadata->>'anime_key'), occurred_at DESC, id DESC)
    WHERE client = 'miiru' AND kind = 'episode_finished';

CREATE INDEX telemetry_miiru_mined
    ON telemetry_events (user_id, occurred_at DESC, id DESC)
    WHERE client = 'miiru' AND kind = 'term_mined';

CREATE INDEX telemetry_miiru_source
    ON telemetry_events (user_id, (metadata->>'source_url'))
    WHERE client = 'miiru' AND kind = 'term_mined';

CREATE INDEX telemetry_miiru_terms
    ON telemetry_events USING gin ((metadata->'counts'))
    WHERE client = 'miiru' AND kind = 'episode_terms';

CREATE INDEX telemetry_miiru_kinds
    ON telemetry_events (user_id, kind, occurred_at DESC)
    WHERE client = 'miiru';

CREATE INDEX telemetry_anime_key ON telemetry_events (user_id, (metadata->>'anime_key'), occurred_at DESC)
    WHERE metadata->>'anime_key' IS NOT NULL;

CREATE INDEX telemetry_session ON telemetry_events (user_id, (metadata->>'session_id'))
    WHERE metadata->>'session_id' IS NOT NULL;

CREATE INDEX telemetry_miiru_retention
    ON telemetry_events (user_id, (metadata->>'episode_key'), occurred_at DESC, id DESC)
    WHERE client = 'miiru' AND kind = 'anki_retention';
