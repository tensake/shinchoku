use chrono::{Datelike, Days, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::{
    error::{Error, Result},
    learning,
};

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Period {
    Day,
    Week,
    #[default]
    Month,
    Year,
}

impl Period {
    pub fn name(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
            Self::Year => "year",
        }
    }

    fn start(self, today: NaiveDate) -> NaiveDate {
        match self {
            Self::Day => today,
            Self::Week => today - Days::new(u64::from(today.weekday().num_days_from_monday())),
            Self::Month => today.with_day(1).expect("valid month start"),
            Self::Year => today.with_ordinal(1).expect("valid year start"),
        }
    }
}

#[derive(Default, Deserialize)]
pub struct Query {
    #[serde(default)]
    pub period: Period,
    pub metric: Option<String>,
}

#[derive(FromRow, Serialize)]
pub struct Amount {
    pub key: String,
    pub label: String,
    pub unit: String,
    pub amount: f64,
}

#[derive(Serialize)]
pub struct Recap {
    pub since: NaiveDate,
    pub through: NaiveDate,
    pub mined: i64,
    pub completed: i64,
    pub active_ms: i64,
    pub top_title: Option<String>,
    pub metrics: Vec<Amount>,
}

pub async fn recap(db: &PgPool, user: Uuid, language: &str, period: Period) -> Result<Recap> {
    let through = Utc::now().date_naive();
    let since = period.start(through);
    let from = since.and_hms_opt(0, 0, 0).expect("midnight").and_utc();
    let now = Utc::now();
    let metrics = sqlx::query_as::<_, Amount>(
        "SELECT m.key, m.label, m.unit,
         (CASE WHEN m.unit = 'percentage' THEN (array_agg(e.amount ORDER BY e.occurred_at DESC, e.id DESC))[1]
         ELSE sum(e.amount) FILTER (WHERE shinchoku_event_kind(e.source, e.metadata) = 0) END)::float8 AS amount
         FROM metrics m JOIN events e ON e.user_id = m.user_id AND e.metric = m.key
         WHERE e.user_id = $1 AND e.language = $2 AND e.occurred_at >= $3 AND e.occurred_at <= $4
         GROUP BY m.key, m.label, m.unit
         HAVING m.unit = 'percentage' OR count(*) FILTER (WHERE shinchoku_event_kind(e.source, e.metadata) = 0) > 0
         ORDER BY m.label",
    ).bind(user).bind(language).bind(from).bind(now).fetch_all(db);
    let activity = sqlx::query_as::<_, (i64,i64,i64)>(
        "SELECT count(*) FILTER (WHERE kind = 'term_mined'), count(*) FILTER (WHERE kind = 'episode_finished'),
         coalesce(sum(duration_ms) FILTER (WHERE kind = 'activity'), 0)::bigint
         FROM telemetry_events WHERE user_id = $1 AND language = $2 AND occurred_at >= $3 AND occurred_at <= $4",
    ).bind(user).bind(language).bind(from).bind(now).fetch_one(db);
    let title = sqlx::query_scalar::<_, String>(
        "SELECT max(metadata->>'anime_title') FROM telemetry_events
         WHERE user_id = $1 AND language = $2 AND kind = 'episode_finished'
         AND occurred_at >= $3 AND occurred_at <= $4 AND metadata->>'anime_title' IS NOT NULL
         GROUP BY coalesce(metadata->>'anime_key', metadata->>'anime_title') ORDER BY count(*) DESC, 1 LIMIT 1",
    ).bind(user).bind(language).bind(from).bind(now).fetch_optional(db);
    let (metrics, (mined, completed, active_ms), top_title) =
        tokio::try_join!(metrics, activity, title)?;
    Ok(Recap {
        since,
        through,
        mined,
        completed,
        active_ms,
        top_title,
        metrics,
    })
}

#[derive(FromRow, Serialize)]
pub struct Ranking {
    pub place: i64,
    pub name: String,
    pub amount: f64,
}

#[derive(FromRow, Serialize)]
pub struct BoardMetric {
    pub key: String,
    pub label: String,
    pub unit: String,
}

#[derive(Serialize)]
pub struct Board {
    pub since: NaiveDate,
    pub through: NaiveDate,
    pub metric: String,
    pub metrics: Vec<BoardMetric>,
    pub rows: Vec<Ranking>,
    pub participating: bool,
}

pub async fn participate(db: &PgPool, user: Uuid, enable: bool) -> Result<()> {
    sqlx::query("UPDATE accounts SET leaderboard_opt_in = $2 WHERE id = $1")
        .bind(user)
        .bind(enable)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn board(db: &PgPool, user: Uuid, language: &str, query: Query) -> Result<Board> {
    let metric = query.metric.unwrap_or_else(|| "mined_words".into());
    if !learning::valid_key(metric.split(':').next().unwrap_or_default()) {
        return Err(Error::bad("Invalid leaderboard metric"));
    }
    let through = Utc::now().date_naive();
    let since = query.period.start(through);
    let from = since.and_hms_opt(0, 0, 0).expect("midnight").and_utc();
    let now = Utc::now();
    let metrics = sqlx::query_as::<_, BoardMetric>(
        "SELECT metric.key || ':' || metric.unit AS key, min(metric.label) AS label, metric.unit
         FROM metrics metric JOIN accounts a ON a.id = metric.user_id
         WHERE (a.leaderboard_opt_in OR a.id = $1) AND metric.key <> 'mined_words'
         GROUP BY metric.key, metric.unit ORDER BY label LIMIT 500",
    )
    .bind(user)
    .fetch_all(db);
    let participating =
        sqlx::query_scalar::<_, bool>("SELECT leaderboard_opt_in FROM accounts WHERE id=$1")
            .bind(user)
            .fetch_one(db);
    let results = sqlx::query_as::<_, Ranking>(
        "WITH scores AS (
          SELECT a.id, a.display_name AS name, count(*)::float8 AS amount
          FROM telemetry_events e JOIN accounts a ON a.id = e.user_id AND a.leaderboard_opt_in
          WHERE $1 = 'mined_words' AND e.kind = 'term_mined' AND e.language = $2 AND e.occurred_at BETWEEN $3 AND $4
          GROUP BY a.id
          UNION ALL
          SELECT a.id, a.display_name AS name,
            (CASE WHEN m.unit = 'percentage' THEN (array_agg(e.amount ORDER BY e.occurred_at DESC, e.id DESC))[1]
             ELSE sum(e.amount) FILTER (WHERE shinchoku_event_kind(e.source, e.metadata) = 0) END)::float8
          FROM events e JOIN accounts a ON a.id = e.user_id AND a.leaderboard_opt_in
          JOIN metrics m ON m.user_id = e.user_id AND m.key = e.metric
          WHERE $1 <> 'mined_words' AND e.metric = split_part($1, ':', 1)
            AND m.unit = split_part($1, ':', 2)
            AND e.language = $2 AND e.occurred_at BETWEEN $3 AND $4
          GROUP BY a.id,m.unit
          UNION ALL
          SELECT a.id, a.display_name AS name, sum(t.duration_ms)::float8 / 3600000 AS amount
          FROM telemetry_events t JOIN accounts a ON a.id = t.user_id AND a.leaderboard_opt_in
          WHERE $1 = 'watch_time:hours' AND t.kind = 'activity' AND t.language = $2
            AND t.occurred_at BETWEEN $3 AND $4 AND NOT EXISTS (
              SELECT 1 FROM events e WHERE e.user_id = a.id AND e.metric = 'watch_time' AND e.language = $2
                AND e.occurred_at BETWEEN $3 AND $4 AND shinchoku_event_kind(e.source, e.metadata) = 0
            )
          GROUP BY a.id
         )
         SELECT dense_rank() OVER (ORDER BY amount DESC) AS place, name, amount
         FROM scores WHERE amount IS NOT NULL ORDER BY amount DESC, name, id LIMIT 50",
    );
    let (mut metrics, participating) = tokio::try_join!(metrics, participating)?;
    let metric = if metric == "mined_words" {
        metric
    } else {
        metrics
            .iter()
            .find(|candidate| {
                candidate.key == metric
                    || candidate
                        .key
                        .split_once(':')
                        .is_some_and(|(key, _)| key == metric)
            })
            .ok_or_else(|| Error::bad("Unknown leaderboard metric"))?
            .key
            .clone()
    };
    metrics.insert(
        0,
        BoardMetric {
            key: "mined_words".into(),
            label: "Words mined".into(),
            unit: "count".into(),
        },
    );
    let rows = results
        .bind(&metric)
        .bind(language)
        .bind(from)
        .bind(now)
        .fetch_all(db)
        .await?;
    Ok(Board {
        since,
        through,
        metric,
        metrics,
        rows,
        participating,
    })
}
