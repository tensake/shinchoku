-- Additive events are increments. An absolute checkpoint sets the total for
-- a metric and language. Later opening imports establish a minimum instead
-- of adding a second copy of learning already covered by the checkpoint.
CREATE FUNCTION shinchoku_event_kind(event_source text, event_metadata jsonb)
RETURNS smallint
LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE
AS $$ SELECT (CASE
    WHEN event_metadata->'checkpoint' = 'true'::jsonb
       OR (event_source = 'manual' AND event_metadata->'baseline' = 'true'::jsonb) THEN 2
    WHEN event_metadata->'baseline' = 'true'::jsonb THEN 1
    ELSE 0
END)::smallint $$;

-- The state stores [running total, whether an absolute checkpoint was seen].
CREATE FUNCTION shinchoku_total_step(state numeric[], amount numeric, kind smallint)
RETURNS numeric[]
LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE
AS $$ SELECT CASE
    WHEN kind = 2 THEN ARRAY[amount, 1::numeric]
    WHEN kind = 1 AND state[2] = 1 THEN ARRAY[greatest(state[1], amount), state[2]]
    ELSE ARRAY[state[1] + amount, state[2]]
END $$;

CREATE AGGREGATE shinchoku_total(numeric, smallint) (
    SFUNC = shinchoku_total_step,
    STYPE = numeric[],
    INITCOND = '{0,0}'
);
