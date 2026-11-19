use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::{
    error::{Error, Result},
    learning::Pagination,
};

#[derive(Deserialize, Default)]
pub struct MiningSearch {
    pub q: Option<String>,
    pub max: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Serialize)]
pub struct MiningPage {
    pub events: Vec<MinedTerm>,
    pub next_offset: Option<i64>,
}

#[derive(Serialize, FromRow)]
pub struct MinedTerm {
    pub id: Uuid,
    pub occurred_at: DateTime<Utc>,
    pub term: String,
    pub resource: Option<Value>,
    pub metadata: Value,
    pub later_encounters: i64,
    pub later_titles: i64,
}

pub async fn mining(db: &PgPool, user: Uuid, search: MiningSearch) -> Result<MiningPage> {
    let q = search.q.as_deref().unwrap_or_default().trim();
    if q.chars().count() > 1200 || q.chars().any(char::is_control) {
        return Err(Error::bad(
            "Search with a word, phrase, or source URL up to 1,200 characters",
        ));
    }
    let (max, offset) = Pagination {
        max: search.max,
        offset: search.offset,
    }
    .bounds()?;
    let exact_link = q.starts_with("http://") || q.starts_with("https://");
    let mut events: Vec<MinedTerm> = sqlx::query_as(
        "WITH page AS (
            SELECT id, user_id, occurred_at, term, resource, metadata
            FROM telemetry_events mined WHERE user_id = $1 AND client = 'miiru' AND kind = 'term_mined'
            AND (metadata ? 'version' OR NOT EXISTS (
                SELECT 1 FROM telemetry_events enriched
                WHERE enriched.user_id = mined.user_id AND enriched.client = 'miiru' AND enriched.kind = 'term_mined'
                AND enriched.occurred_at = mined.occurred_at AND enriched.term = mined.term
                AND enriched.resource = mined.resource AND enriched.metadata ? 'version'
            ))
            AND term IS NOT NULL AND (
                $2 = '' OR ($3 AND metadata->>'source_url' = $2)
                OR (NOT $3 AND (strpos(lower(term), lower($2)) > 0
                    OR strpos(lower(coalesce(metadata->>'sentence', '')), lower($2)) > 0))
            ) ORDER BY occurred_at DESC, id DESC LIMIT $4 OFFSET $5
        )
        SELECT page.id, page.occurred_at, page.term, page.resource, page.metadata,
            encounters.later_encounters, encounters.later_titles
        FROM page CROSS JOIN LATERAL (
            SELECT COALESCE(sum(CASE WHEN jsonb_typeof(later.metadata->'counts'->lower(page.term)) = 'number'
                THEN least(1000000, greatest(0, (later.metadata->'counts'->>lower(page.term))::numeric))
                ELSE 0 END), 0)::bigint AS later_encounters,
                count(DISTINCT later.metadata->>'anime_key') AS later_titles
            FROM telemetry_events later
            WHERE later.user_id = page.user_id AND later.client = 'miiru'
                AND later.kind = 'episode_terms' AND later.occurred_at > page.occurred_at
                AND later.metadata->'counts' ? lower(page.term)
                AND later.metadata->>'anime_key' <> page.metadata->>'anime_key'
        ) encounters ORDER BY page.occurred_at DESC, page.id DESC"
    ).bind(user).bind(q).bind(exact_link).bind(max + 1).bind(offset).fetch_all(db).await?;
    let next_offset = (events.len() > max as usize).then_some(offset + max);
    events.truncate(max as usize);
    Ok(MiningPage {
        events,
        next_offset,
    })
}

#[derive(Deserialize)]
pub struct Scope {
    pub anime: Option<String>,
    pub period: Option<String>,
}

impl Scope {
    pub fn period(&self) -> &str {
        if self.period.as_deref() == Some("month") {
            "month"
        } else {
            "week"
        }
    }
}

#[derive(FromRow)]
pub struct Episode {
    pub id: Uuid,
    pub occurred_at: DateTime<Utc>,
    pub metadata: Value,
    pub watch_number: i64,
}

#[derive(FromRow)]
pub struct Bucket {
    pub label: String,
    pub viewed: f64,
    pub uninterrupted: f64,
}

#[derive(FromRow)]
pub struct Tally {
    pub label: String,
    pub amount: f64,
}

#[derive(FromRow)]
pub struct Hour {
    pub label: String,
    pub active_ms: f64,
    pub mined: i64,
}

#[derive(FromRow)]
pub struct Retention {
    pub metadata: Value,
    pub remembered: i64,
    pub reviews: i64,
    pub total_remembered: i64,
    pub total_reviews: i64,
}

pub struct Report {
    pub titles: Vec<(String, String)>,
    pub episodes: Vec<Episode>,
    pub trend: Vec<Bucket>,
    pub kanji: Vec<Tally>,
    pub styles: Vec<Tally>,
    pub actors: Vec<Tally>,
    pub hours: Vec<Hour>,
    pub retention: Vec<Retention>,
}

const REPORT_SQL: &str = "
SELECT counts.key AS label, sum(CASE WHEN jsonb_typeof(counts.value) = 'number'
    THEN least(1000000000, greatest(0, counts.value::text::numeric))
    ELSE 0 END)::float8 AS amount
FROM telemetry_events e
CROSS JOIN LATERAL jsonb_each(
    CASE WHEN jsonb_typeof(e.metadata #> $4::text[]) = 'object'
    THEN e.metadata #> $4::text[] ELSE '{}'::jsonb END
) counts
WHERE user_id = $1 AND client = 'miiru' AND kind = $3
AND ($2::text IS NULL OR e.metadata->>'anime_key' = $2)
GROUP BY counts.key ORDER BY amount DESC, label LIMIT $5";

async fn tally(
    db: &PgPool,
    user: Uuid,
    anime: Option<&str>,
    kind: &str,
    path: &[&str],
    limit: i64,
) -> Result<Vec<Tally>> {
    Ok(sqlx::query_as(REPORT_SQL)
        .bind(user)
        .bind(anime)
        .bind(kind)
        .bind(path)
        .bind(limit)
        .fetch_all(db)
        .await?)
}

pub async fn report(db: &PgPool, user: Uuid, scope: &Scope) -> Result<Report> {
    let anime = scope.anime.as_deref().filter(|key| !key.is_empty());
    let titles = sqlx::query_as::<_, (String, String)>(
        "SELECT metadata->>'anime_key', max(metadata->>'anime_title') AS title
        FROM telemetry_events WHERE user_id = $1 AND client = 'miiru' AND kind IN ('episode_finished', 'anki_retention')
        AND metadata->>'anime_key' IS NOT NULL AND metadata->>'anime_title' IS NOT NULL
        GROUP BY metadata->>'anime_key' ORDER BY title LIMIT 500",
    )
    .bind(user)
    .fetch_all(db);
    let episodes = sqlx::query_as::<_, Episode>(
        "WITH finishes AS (
            SELECT id, occurred_at, metadata, row_number() OVER (
                PARTITION BY metadata->>'episode_key' ORDER BY occurred_at, id
            ) AS watch_number
            FROM telemetry_events
            WHERE user_id = $1 AND client = 'miiru' AND kind = 'episode_finished'
            AND metadata->>'episode_key' IS NOT NULL
            AND ($2::text IS NULL OR metadata->>'anime_key' = $2)
        )
        SELECT id, occurred_at, metadata, watch_number
        FROM finishes ORDER BY occurred_at DESC, id DESC LIMIT 100",
    )
    .bind(user)
    .bind(anime)
    .fetch_all(db);
    let trend = sqlx::query_as::<_, Bucket>(
        "SELECT date_trunc($3, occurred_at AT TIME ZONE 'UTC')::date::text AS label,
        sum(CASE WHEN jsonb_typeof(metadata#>'{observation,viewed_cues}') = 'number'
            THEN least(1000000, greatest(0, (metadata#>>'{observation,viewed_cues}')::numeric))
            ELSE 0 END)::float8 AS viewed,
        sum(CASE WHEN jsonb_typeof(metadata#>'{observation,uninterrupted_cues}') = 'number'
            THEN least(1000000, greatest(0, (metadata#>>'{observation,uninterrupted_cues}')::numeric))
            ELSE 0 END)::float8 AS uninterrupted
        FROM telemetry_events WHERE user_id = $1 AND client = 'miiru' AND kind = 'episode_finished'
        AND ($2::text IS NULL OR metadata->>'anime_key' = $2)
        AND occurred_at >= now() - interval '1 year'
        GROUP BY label ORDER BY label",
    ).bind(user).bind(anime).bind(scope.period()).fetch_all(db);
    let actors = sqlx::query_as::<_, Tally>(
        "SELECT max(actor->>'name') AS label,
            sum(CASE WHEN jsonb_typeof(actor->'dialogue_ms') = 'number'
                THEN least(604800000, greatest(0, (actor->>'dialogue_ms')::numeric))
                ELSE 0 END)::float8 AS amount
        FROM telemetry_events e CROSS JOIN LATERAL jsonb_array_elements(
            CASE WHEN jsonb_typeof(e.metadata->'voice_actors') = 'array'
            THEN e.metadata->'voice_actors' ELSE '[]'::jsonb END
        ) actor
        WHERE user_id = $1 AND client = 'miiru' AND kind = 'episode_finished'
        AND ($2::text IS NULL OR e.metadata->>'anime_key' = $2)
        AND actor->>'id' IS NOT NULL AND actor->>'name' IS NOT NULL GROUP BY actor->>'id'
        ORDER BY amount DESC, label LIMIT 30",
    )
    .bind(user)
    .bind(anime)
    .fetch_all(db);
    let hours = sqlx::query_as::<_, Hour>(
        "SELECT metadata->>'local_hour' AS label,
        COALESCE(sum(duration_ms) FILTER (WHERE kind = 'activity'), 0)::float8 AS active_ms,
        count(*) FILTER (WHERE kind = 'term_mined') AS mined
        FROM telemetry_events WHERE user_id = $1 AND client = 'miiru'
        AND kind IN ('activity', 'term_mined') AND metadata->>'local_hour' ~ '^([0-9]|1[0-9]|2[0-3])$'
        AND ($2::text IS NULL OR metadata->>'anime_key' = $2) AND occurred_at >= now() - interval '90 days'
        GROUP BY label ORDER BY (metadata->>'local_hour')::integer",
    ).bind(user).bind(anime).fetch_all(db);
    let retention = sqlx::query_as::<_, Retention>(
        "WITH latest AS (
            SELECT DISTINCT ON (metadata->>'episode_key') metadata, occurred_at
            FROM telemetry_events WHERE user_id = $1 AND client = 'miiru' AND kind = 'anki_retention'
            AND ($2::text IS NULL OR metadata->>'anime_key' = $2) AND metadata->>'episode_key' IS NOT NULL
            ORDER BY metadata->>'episode_key', occurred_at DESC, id DESC
        ), observations AS (
            SELECT metadata, occurred_at,
                (CASE WHEN jsonb_typeof(metadata->'remembered') = 'number'
                    THEN least(1000000000, greatest(0, (metadata->>'remembered')::numeric)) ELSE 0 END)::bigint
                    AS remembered,
                (CASE WHEN jsonb_typeof(metadata->'reviews') = 'number'
                    THEN least(1000000000, greatest(0, (metadata->>'reviews')::numeric)) ELSE 0 END)::bigint
                    AS reviews
            FROM latest
        )
        SELECT metadata, least(remembered, reviews) AS remembered, reviews,
            (sum(least(remembered, reviews)) OVER ())::bigint AS total_remembered,
            (sum(reviews) OVER ())::bigint AS total_reviews
        FROM observations WHERE reviews > 0
        ORDER BY occurred_at DESC, metadata->>'episode_key' LIMIT 100",
    ).bind(user).bind(anime).fetch_all(db);
    let (titles, episodes, trend, kanji, styles, actors, hours, retention) = tokio::try_join!(
        async { Ok::<_, Error>(titles.await?) },
        async { Ok::<_, Error>(episodes.await?) },
        async { Ok::<_, Error>(trend.await?) },
        tally(db, user, anime, "episode_kanji", &["counts"], 300),
        tally(
            db,
            user,
            anime,
            "episode_finished",
            &["observation", "style_cues"],
            12
        ),
        async { Ok::<_, Error>(actors.await?) },
        async { Ok::<_, Error>(hours.await?) },
        async { Ok::<_, Error>(retention.await?) },
    )?;
    Ok(Report {
        titles,
        episodes,
        trend,
        kanji,
        styles,
        actors,
        hours,
        retention,
    })
}
