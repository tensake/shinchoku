use chrono::{DateTime, Days, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use crate::error::{Error, Result};

pub const DEFAULT_MAX: i64 = 50;
pub const MAX_PAGE: i64 = 200;
const MAX_AMOUNT: Decimal = Decimal::from_parts(1_000_000_000, 0, 0, false, 0);

const STANDARD: &[(&str, &str, &str)] = &[
    ("vocabulary", "Vocabulary", "count"),
    ("kanji", "Kanji", "count"),
    ("grammar", "Grammar", "percentage"),
    ("watch_time", "Watching time", "hours"),
    ("read_time", "Reading time", "hours"),
    ("listen_time", "Listening time", "hours"),
    ("speak_time", "Speaking time", "hours"),
    ("write_time", "Writing time", "hours"),
    ("study_time", "Study time", "hours"),
];

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    Count,
    Hours,
    Percentage,
}

impl Unit {
    fn as_str(self) -> &'static str {
        match self {
            Self::Count => "count",
            Self::Hours => "hours",
            Self::Percentage => "percentage",
        }
    }
}

#[derive(Debug, Serialize, FromRow)]
pub struct Metric {
    pub key: String,
    pub label: String,
    pub unit: String,
    pub kind: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewMetric {
    pub key: String,
    pub label: String,
    pub unit: Unit,
}

pub async fn seed_metrics(conn: &mut PgConnection, user: Uuid) -> Result<()> {
    let mut query =
        sqlx::QueryBuilder::new("INSERT INTO metrics (user_id, key, label, unit, kind) ");
    query.push_values(STANDARD, |mut builder, &(key, label, unit)| {
        builder
            .push_bind(user)
            .push_bind(key)
            .push_bind(label)
            .push_bind(unit)
            .push_bind("standard");
    });
    query.build().execute(conn).await?;
    Ok(())
}

pub async fn metrics(db: &PgPool, user: Uuid) -> Result<Vec<Metric>> {
    Ok(
        sqlx::query_as(
            "SELECT key, label, unit, kind FROM metrics WHERE user_id = $1 ORDER BY key",
        )
        .bind(user)
        .fetch_all(db)
        .await?,
    )
}

pub async fn metric(db: &PgPool, user: Uuid, key: &str) -> Result<Metric> {
    if !valid_key(key) {
        return Err(Error::bad("Invalid metric key"));
    }
    sqlx::query_as("SELECT key, label, unit, kind FROM metrics WHERE user_id = $1 AND key = $2")
        .bind(user)
        .bind(key)
        .fetch_optional(db)
        .await?
        .ok_or_else(Error::missing)
}

fn validate_metric_label(label: &str) -> Result<()> {
    if label.trim().is_empty() || label.chars().count() > 80 || label.chars().any(char::is_control)
    {
        return Err(Error::bad("Use a label of 1 to 80 characters"));
    }
    Ok(())
}

// Metric registration, ingestion and removal must agree on the state of each key.
pub(crate) async fn lock_metric(conn: &mut PgConnection, user: Uuid, key: &str) -> Result<()> {
    if !valid_key(key) {
        return Err(Error::bad("Use a snake_case key of up to 64 characters"));
    }
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 1040))")
        .bind(format!("{user}:{key}"))
        .execute(conn)
        .await?;
    Ok(())
}

async fn register_metric(
    conn: &mut PgConnection,
    user: Uuid,
    key: &str,
    label: &str,
    unit: Option<Unit>,
) -> Result<Metric> {
    validate_metric_label(label)?;
    let removed: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM removed_custom_metrics WHERE user_id = $1 AND key = $2)",
    )
    .bind(user)
    .bind(key)
    .fetch_one(&mut *conn)
    .await?;
    if removed {
        return Err(Error::forbidden(
            "This custom metric was removed in Settings / Data",
        ));
    }
    let unit =
        unit.ok_or_else(|| Error::bad("Supply metric_unit when logging a new custom metric"))?;
    sqlx::query_as(
        "INSERT INTO metrics (user_id, key, label, unit, kind) VALUES ($1,$2,$3,$4,'custom')
         ON CONFLICT (user_id, key) DO NOTHING RETURNING key, label, unit, kind",
    )
    .bind(user)
    .bind(key)
    .bind(label.trim())
    .bind(unit.as_str())
    .fetch_optional(conn)
    .await?
    .ok_or_else(|| Error::conflict("A metric with that key already exists"))
}

pub async fn create_metric(db: &PgPool, user: Uuid, data: NewMetric) -> Result<Metric> {
    let mut tx = db.begin().await?;
    lock_metric(&mut tx, user, &data.key).await?;
    let metric = register_metric(&mut tx, user, &data.key, &data.label, Some(data.unit)).await?;
    tx.commit().await?;
    Ok(metric)
}

pub async fn remove_metric(db: &PgPool, user: Uuid, key: &str) -> Result<()> {
    let mut tx = db.begin().await?;
    lock_metric(&mut tx, user, key).await?;
    if STANDARD.iter().any(|(standard, _, _)| *standard == key) {
        return Err(Error::forbidden("Built-in metrics cannot be removed"));
    }
    let deleted =
        sqlx::query("DELETE FROM metrics WHERE user_id = $1 AND key = $2 AND kind = 'custom'")
            .bind(user)
            .bind(key)
            .execute(&mut *tx)
            .await?
            .rows_affected();
    if deleted == 0 {
        return Err(Error::missing());
    }
    sqlx::query("INSERT INTO removed_custom_metrics (user_id, key) VALUES ($1, $2)")
        .bind(user)
        .bind(key)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn allow_metric(db: &PgPool, user: Uuid, key: &str) -> Result<()> {
    let mut tx = db.begin().await?;
    lock_metric(&mut tx, user, key).await?;
    sqlx::query("DELETE FROM removed_custom_metrics WHERE user_id = $1 AND key = $2")
        .bind(user)
        .bind(key)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn removed_metrics(conn: &mut PgConnection, user: Uuid) -> Result<Vec<String>> {
    Ok(
        sqlx::query_scalar(
            "SELECT key FROM removed_custom_metrics WHERE user_id = $1 ORDER BY key",
        )
        .bind(user)
        .fetch_all(conn)
        .await?,
    )
}

pub(crate) fn valid_key(key: &str) -> bool {
    key.len() <= 64
        && key.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && key
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}

pub(crate) fn valid_source(source: &str) -> bool {
    !source.is_empty()
        && source.len() <= 64
        && source.bytes().all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'-' | b'.')
        })
}

pub fn language(value: &str) -> Result<String> {
    let mut parts = value.split('-');
    let first = parts.next().unwrap_or_default();
    if value.len() > 35
        || !(2..=8).contains(&first.len())
        || !first.bytes().all(|c| c.is_ascii_alphabetic())
        || !parts.all(|part| {
            (1..=8).contains(&part.len()) && part.bytes().all(|c| c.is_ascii_alphanumeric())
        })
    {
        return Err(Error::bad("Use a language tag such as ja, en or zh-hant"));
    }
    Ok(value.to_ascii_lowercase())
}

pub(crate) fn validate_amount(amount: Decimal, unit: &str, checkpoint: bool) -> Result<()> {
    if unit == "percentage" {
        if !(Decimal::ZERO..=Decimal::ONE_HUNDRED).contains(&amount) {
            return Err(Error::bad("Percentage amounts must be between 0 and 100"));
        }
    } else if amount < Decimal::ZERO || (!checkpoint && amount.is_zero()) || amount > MAX_AMOUNT {
        return Err(Error::bad(if checkpoint {
            "Checkpoint amounts must be between 0 and 1000000000"
        } else {
            "Amount must be positive and at most 1000000000"
        }));
    }
    if amount.normalize().scale() > 6 {
        return Err(Error::bad("Amount must have at most six decimal places"));
    }
    if unit == "count" && !amount.fract().is_zero() {
        return Err(Error::bad("Count amounts must be whole numbers"));
    }
    Ok(())
}

pub fn is_checkpoint(source: &str, metadata: &Value) -> bool {
    metadata["checkpoint"].as_bool() == Some(true)
        || (source == "manual" && metadata["baseline"].as_bool() == Some(true))
}

pub(crate) fn validate_metadata(metadata: &Value) -> Result<()> {
    if !metadata.is_object() || metadata.to_string().len() > 16 * 1024 {
        return Err(Error::bad(
            "Metadata must be a JSON object of at most 16 KiB",
        ));
    }
    fn contains_nul(value: &Value) -> bool {
        match value {
            Value::String(text) => text.contains('\0'),
            Value::Array(items) => items.iter().any(contains_nul),
            Value::Object(fields) => fields
                .iter()
                .any(|(key, value)| key.contains('\0') || contains_nul(value)),
            _ => false,
        }
    }
    if contains_nul(metadata) {
        return Err(Error::bad("Metadata cannot contain NUL characters"));
    }
    Ok(())
}

pub(crate) fn validate_timestamp(at: DateTime<Utc>) -> Result<DateTime<Utc>> {
    // PostgreSQL stores microseconds. Normalize before comparing retried requests.
    if !(1970..=9999).contains(&chrono::Datelike::year(&at)) {
        return Err(Error::bad("Event time must be between 1970 and 9999"));
    }
    DateTime::from_timestamp_micros(at.timestamp_micros())
        .ok_or_else(|| Error::bad("Invalid event time"))
}

#[derive(Serialize, FromRow)]
pub struct Event {
    pub id: Uuid,
    pub metric: String,
    pub amount: Decimal,
    pub source: String,
    pub language: String,
    pub occurred_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub external_id: Option<String>,
    pub metadata: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewEvent {
    pub metric: String,
    pub metric_unit: Option<Unit>,
    pub metric_label: Option<String>,
    pub amount: Decimal,
    pub source: String,
    pub language: Option<String>,
    pub occurred_at: Option<DateTime<Utc>>,
    pub external_id: Option<String>,
    #[serde(default = "empty_object")]
    pub metadata: Value,
}

fn empty_object() -> Value {
    json!({})
}

pub async fn add_event(
    db: &PgPool,
    user: Uuid,
    default_language: &str,
    data: NewEvent,
) -> Result<(Event, bool)> {
    let mut tx = db.begin().await?;
    let result = add_event_in(&mut tx, user, default_language, data).await?;
    tx.commit().await?;
    Ok(result)
}

pub(crate) async fn add_event_in(
    conn: &mut PgConnection,
    user: Uuid,
    default_language: &str,
    data: NewEvent,
) -> Result<(Event, bool)> {
    if !valid_source(&data.source) {
        return Err(Error::bad(
            "Source must be 1 to 64 lowercase letters, digits, dots, underscores or hyphens",
        ));
    }
    if data
        .external_id
        .as_ref()
        .is_some_and(|id| id.is_empty() || id.len() > 200 || id.chars().any(char::is_control))
    {
        return Err(Error::bad(
            "External ID must be 1 to 200 bytes without control characters",
        ));
    }
    validate_metadata(&data.metadata)?;
    let language = language(data.language.as_deref().unwrap_or(default_language))?;
    let occurred_at = data.occurred_at.map(validate_timestamp).transpose()?;
    crate::private_logs::require_plaintext(conn, user).await?;
    lock_metric(conn, user, &data.metric).await?;
    let existing = sqlx::query_as::<_, Metric>(
        "SELECT key, label, unit, kind FROM metrics WHERE user_id = $1 AND key = $2",
    )
    .bind(user)
    .bind(&data.metric)
    .fetch_optional(&mut *conn)
    .await?;
    let metric = match existing {
        Some(metric) => {
            if data
                .metric_unit
                .is_some_and(|unit| unit.as_str() != metric.unit)
            {
                return Err(Error::conflict(
                    "The supplied unit differs from the registered metric unit",
                ));
            }
            metric
        }
        None => {
            let derived_label;
            let label = if let Some(label) = data.metric_label.as_deref() {
                label
            } else {
                derived_label = data.metric.replace('_', " ");
                &derived_label
            };
            register_metric(conn, user, &data.metric, label, data.metric_unit).await?
        }
    };
    validate_amount(
        data.amount,
        &metric.unit,
        is_checkpoint(&data.source, &data.metadata),
    )?;
    let inserted = sqlx::query_as::<_, Event>(
        "INSERT INTO events (id,user_id,metric,amount,source,language,occurred_at,external_id,metadata)
         VALUES ($1,$2,$3,$4,$5,$6,coalesce($7,now()),$8,$9)
         ON CONFLICT (user_id, source, external_id) DO NOTHING RETURNING *"
    ).bind(Uuid::new_v4()).bind(user).bind(&data.metric).bind(data.amount).bind(&data.source)
        .bind(&language).bind(occurred_at).bind(&data.external_id).bind(&data.metadata)
        .fetch_optional(&mut *conn).await?;
    let Some(event) = inserted else {
        let event = sqlx::query_as::<_, Event>("SELECT * FROM events WHERE user_id = $1 AND source = $2 AND external_id = $3 FOR SHARE")
            .bind(user).bind(&data.source).bind(&data.external_id).fetch_optional(&mut *conn).await?
            .ok_or_else(|| Error::conflict("This external ID was modified concurrently. Retry the request."))?;
        if event.metric != data.metric
            || event.amount != data.amount
            || (data.language.is_some() && event.language != language)
            || event.metadata != data.metadata
            || occurred_at.is_some_and(|at| at != event.occurred_at)
        {
            return Err(Error::conflict(
                "This source and external ID already identify a different event",
            ));
        }
        return Ok((event, false));
    };
    Ok((event, true))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventUpdate {
    pub metric: Option<String>,
    pub amount: Option<Decimal>,
    pub occurred_at: Option<DateTime<Utc>>,
    pub language: Option<String>,
    pub metadata: Option<Value>,
}

pub async fn update_event(db: &PgPool, user: Uuid, id: Uuid, data: EventUpdate) -> Result<Event> {
    let mut tx = db.begin().await?;
    if let Some(key) = &data.metric {
        lock_metric(&mut tx, user, key).await?;
    }
    let old = sqlx::query_as::<_, Event>(
        "SELECT * FROM events WHERE user_id = $1 AND id = $2 FOR UPDATE",
    )
    .bind(user)
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(Error::missing)?;
    let key = data.metric.unwrap_or(old.metric);
    if !valid_key(&key) {
        return Err(Error::bad("Invalid metric key"));
    }
    let unit =
        sqlx::query_scalar::<_, String>("SELECT unit FROM metrics WHERE user_id = $1 AND key = $2")
            .bind(user)
            .bind(&key)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(Error::missing)?;
    let amount = data.amount.unwrap_or(old.amount);
    let metadata = data.metadata.unwrap_or(old.metadata);
    validate_metadata(&metadata)?;
    validate_amount(amount, &unit, is_checkpoint(&old.source, &metadata))?;
    let at = validate_timestamp(data.occurred_at.unwrap_or(old.occurred_at))?;
    let language = language(data.language.as_deref().unwrap_or(&old.language))?;
    let result = sqlx::query_as(
        "UPDATE events SET metric = $3, amount = $4, occurred_at = $5, language = $6, metadata = $7, updated_at = now()
         WHERE user_id = $1 AND id = $2 RETURNING *"
    ).bind(user).bind(id).bind(key).bind(amount).bind(at).bind(language).bind(metadata).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(result)
}

pub async fn get_event(db: &PgPool, user: Uuid, id: Uuid) -> Result<Event> {
    sqlx::query_as("SELECT * FROM events WHERE user_id = $1 AND id = $2")
        .bind(user)
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or_else(Error::missing)
}

pub async fn delete_events(db: &PgPool, user: Uuid, ids: Vec<Uuid>) -> Result<usize> {
    if ids.is_empty() || ids.len() > MAX_PAGE as usize {
        return Err(Error::bad("Supply between 1 and 200 event IDs"));
    }
    let mut ids = ids;
    ids.sort_unstable();
    ids.dedup();
    let mut tx = db.begin().await?;
    let deleted = sqlx::query("DELETE FROM events WHERE user_id = $1 AND id = ANY($2)")
        .bind(user)
        .bind(&ids)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if deleted != ids.len() as u64 {
        return Err(Error::missing());
    }
    tx.commit().await?;
    Ok(ids.len())
}

#[derive(Default, Deserialize)]
pub struct Pagination {
    pub max: Option<i64>,
    pub offset: Option<i64>,
}

impl Pagination {
    pub fn bounds(&self) -> Result<(i64, i64)> {
        let max = self.max.unwrap_or(DEFAULT_MAX);
        let offset = self.offset.unwrap_or(0);
        if !(1..=MAX_PAGE).contains(&max) || !(0..=i64::MAX - MAX_PAGE).contains(&offset) {
            return Err(Error::bad(
                "Max must be 1 to 200 and offset must be a non-negative integer",
            ));
        }
        Ok((max, offset))
    }
}

#[derive(Default, Deserialize)]
pub struct Filter {
    pub metric: Option<String>,
    pub source: Option<String>,
    pub language: Option<String>,
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
}

impl Filter {
    pub fn validate(&mut self) -> Result<()> {
        if self.metric.as_ref().is_some_and(|k| !valid_key(k))
            || self.source.as_ref().is_some_and(|s| !valid_source(s))
        {
            return Err(Error::bad("Invalid metric or source filter"));
        }
        self.language = self.language.as_deref().map(language).transpose()?;
        if self
            .from
            .into_iter()
            .chain(self.to)
            .any(|date| !(1970..=9999).contains(&chrono::Datelike::year(&date)))
        {
            return Err(Error::bad("Filter dates must be between 1970 and 9999"));
        }
        if self.from.zip(self.to).is_some_and(|(a, b)| a >= b) {
            return Err(Error::bad("The from date must precede the to date"));
        }
        Ok(())
    }

    fn start(&self) -> Option<DateTime<Utc>> {
        self.from.map(midnight)
    }

    fn end(&self) -> Option<DateTime<Utc>> {
        self.to.map(midnight)
    }
}

fn midnight(date: NaiveDate) -> DateTime<Utc> {
    date.and_hms_opt(0, 0, 0)
        .expect("midnight is valid")
        .and_utc()
}

#[derive(Serialize)]
pub struct Page {
    pub logs: Vec<Event>,
    pub offset: i64,
    pub max: i64,
    pub next_offset: Option<i64>,
}

pub async fn list_events(
    db: &PgPool,
    user: Uuid,
    filter: Filter,
    pagination: Pagination,
) -> Result<Page> {
    search_events(db, user, filter, pagination, None).await
}

pub async fn search_events(
    db: &PgPool,
    user: Uuid,
    mut filter: Filter,
    pagination: Pagination,
    search: Option<&str>,
) -> Result<Page> {
    let (max, offset) = pagination.bounds()?;
    filter.validate()?;
    let search = search.map(str::trim).filter(|text| !text.is_empty());
    if search.is_some_and(|text| text.chars().count() > 120 || text.contains('\0')) {
        return Err(Error::bad("Use a search term up to 120 characters"));
    }
    let mut logs = sqlx::query_as(
        "SELECT e.* FROM events e JOIN metrics m ON (m.user_id, m.key) = (e.user_id, e.metric)
         WHERE e.user_id = $1
           AND ($2::text IS NULL OR e.metric = $2) AND ($3::text IS NULL OR e.source = $3)
           AND ($4::text IS NULL OR e.language = $4)
           AND ($5::timestamptz IS NULL OR e.occurred_at >= $5) AND ($6::timestamptz IS NULL OR e.occurred_at < $6)
           AND ($9::text IS NULL OR strpos(lower(concat_ws(' ', m.label, e.metric, e.source, e.language,
               e.id::text, e.external_id, e.amount::text, e.metadata->>'note')), lower($9)) > 0
               OR (replace($9, ',', '') ~ '^[0-9]+([.][0-9]+)?$'
                   AND strpos(e.amount::text, replace($9, ',', '')) > 0))
         ORDER BY e.occurred_at DESC, e.id DESC LIMIT $7 OFFSET $8"
    ).bind(user).bind(&filter.metric).bind(&filter.source).bind(&filter.language).bind(filter.start())
        .bind(filter.end()).bind(max + 1).bind(offset).bind(search).fetch_all(db).await?;
    let next_offset = (logs.len() > max as usize).then_some(offset + max);
    logs.truncate(max as usize);
    Ok(Page {
        logs,
        offset,
        max,
        next_offset,
    })
}

#[derive(Clone, Serialize, FromRow)]
pub struct Total {
    pub key: String,
    pub label: String,
    pub unit: String,
    pub kind: String,
    pub value: Option<Decimal>,
    pub events: i64,
}

pub async fn totals(db: &PgPool, user: Uuid, mut filter: Filter) -> Result<Vec<Total>> {
    filter.validate()?;
    let mut out: Vec<Total> = sqlx::query_as(
        "WITH filtered AS (
           SELECT e.metric, e.amount, e.occurred_at, e.id, e.language, m.unit,
                  shinchoku_event_kind(e.source, e.metadata) AS kind
           FROM events e JOIN metrics m ON (m.user_id, m.key) = (e.user_id, e.metric)
           WHERE e.user_id = $1 AND ($2::text IS NULL OR e.metric = $2)
             AND ($3::text IS NULL OR e.source = $3) AND ($4::text IS NULL OR e.language = $4)
             AND ($5::timestamptz IS NULL OR e.occurred_at >= $5)
             AND ($6::timestamptz IS NULL OR e.occurred_at < $6)
         ), language_totals AS (
           SELECT metric, (shinchoku_total(amount, kind ORDER BY occurred_at, id)
               FILTER (WHERE unit <> 'percentage'))[1] AS total, count(*) AS events
           FROM filtered GROUP BY metric, language
         ), aggregates AS (
           SELECT metric, sum(total) AS total, sum(events)::bigint AS events
           FROM language_totals GROUP BY metric
         ), snapshots AS (
           SELECT DISTINCT ON (metric) metric, amount FROM filtered WHERE unit = 'percentage'
           ORDER BY metric, occurred_at DESC, id DESC
         )
         SELECT m.key, m.label, m.unit, m.kind, coalesce(a.events,0) AS events,
           CASE WHEN m.unit = 'percentage' THEN s.amount ELSE coalesce(a.total,0) END AS value
         FROM metrics m LEFT JOIN aggregates a ON a.metric = m.key LEFT JOIN snapshots s ON s.metric = m.key
         WHERE m.user_id = $1 AND ($2::text IS NULL OR m.key = $2)
         ORDER BY m.key"
    ).bind(user).bind(&filter.metric).bind(&filter.source).bind(&filter.language).bind(filter.start()).bind(filter.end())
        .fetch_all(db).await?;
    if filter.source.is_none()
        && filter.from.is_none()
        && filter.to.is_none()
        && filter.metric.as_deref().is_none_or(|m| m == "grammar")
        && filter.language.as_deref().is_none_or(|l| l == "ja")
    {
        let _ = crate::progress::resolve_miiru_grammar_total(db, user, &mut out).await?;
    }
    Ok(out)
}

#[derive(Serialize, FromRow)]
pub struct Point {
    pub date: NaiveDate,
    pub value: Option<Decimal>,
}

#[derive(Serialize, FromRow)]
pub struct Checkpoint {
    pub date: NaiveDate,
    pub amount: Decimal,
    pub language: String,
}

#[derive(Serialize)]
pub struct Series {
    pub metric: Metric,
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub points: Vec<Point>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub checkpoints: Vec<Checkpoint>,
}

pub fn day_range(
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
    today: NaiveDate,
) -> Result<(NaiveDate, NaiveDate)> {
    let to = to.unwrap_or_else(|| today.succ_opt().expect("today is representable"));
    let from = match from {
        Some(date) => date,
        None => to
            .checked_sub_days(Days::new(7))
            .ok_or_else(|| Error::bad("Invalid from date"))?,
    };
    if !(1..=366).contains(&(to - from).num_days()) {
        return Err(Error::bad("Daily series must cover between 1 and 366 days"));
    }
    Ok((from, to))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SeriesMode {
    Daily,
    Change,
    Running,
}

pub async fn series(
    db: &PgPool,
    user: Uuid,
    mut filter: Filter,
    mode: SeriesMode,
) -> Result<Series> {
    filter.validate()?;
    let key = filter
        .metric
        .as_deref()
        .ok_or_else(|| Error::bad("A metric is required"))?;
    let metric = metric(db, user, key).await?;
    let (from, to) = day_range(filter.from, filter.to, Utc::now().date_naive())?;
    let percentage = metric.unit == "percentage";
    let mut tx = db.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *tx)
        .await?;
    let mut previous = if percentage && mode != SeriesMode::Daily {
        sqlx::query_scalar::<_, Decimal>(
            "SELECT amount FROM events WHERE user_id = $1 AND metric = $2 AND occurred_at < $3
             AND ($4::text IS NULL OR source = $4) AND ($5::text IS NULL OR language = $5)
             ORDER BY occurred_at DESC, id DESC LIMIT 1",
        )
        .bind(user)
        .bind(key)
        .bind(midnight(from))
        .bind(&filter.source)
        .bind(&filter.language)
        .fetch_optional(&mut *tx)
        .await?
    } else {
        None
    };
    let sql = if percentage {
        "SELECT DISTINCT ON (date) (occurred_at AT TIME ZONE 'UTC')::date AS date, amount AS value
         FROM events WHERE user_id = $1 AND metric = $2 AND occurred_at >= $3 AND occurred_at < $4
         AND ($5::text IS NULL OR source = $5) AND ($6::text IS NULL OR language = $6)
         ORDER BY date, occurred_at DESC, id DESC"
    } else if mode == SeriesMode::Running {
        RUNNING_COUNTS_SQL
    } else if mode == SeriesMode::Change {
        DAILY_CHANGES_SQL
    } else {
        "SELECT (occurred_at AT TIME ZONE 'UTC')::date AS date, sum(amount) AS value FROM events
         WHERE user_id = $1 AND metric = $2 AND occurred_at >= $3 AND occurred_at < $4
         AND ($5::text IS NULL OR source = $5) AND ($6::text IS NULL OR language = $6)
         AND shinchoku_event_kind(source, metadata) < 2
         GROUP BY date ORDER BY date"
    };
    let query = sqlx::query_as::<_, Point>(sql)
        .bind(user)
        .bind(key)
        .bind(midnight(from))
        .bind(midnight(to))
        .bind(&filter.source)
        .bind(&filter.language);
    let mut rows = query.fetch_all(&mut *tx).await?.into_iter().peekable();
    let checkpoints = if mode == SeriesMode::Running && !percentage {
        sqlx::query_as::<_, Checkpoint>(
            "SELECT DISTINCT ON (date, language) (occurred_at AT TIME ZONE 'UTC')::date AS date, amount, language
             FROM events WHERE user_id = $1 AND metric = $2 AND occurred_at >= $3 AND occurred_at < $4
             AND ($5::text IS NULL OR source = $5) AND ($6::text IS NULL OR language = $6)
             AND shinchoku_event_kind(source, metadata) = 2
             ORDER BY date, language, occurred_at DESC, id DESC"
        ).bind(user).bind(key).bind(midnight(from)).bind(midnight(to)).bind(&filter.source).bind(&filter.language)
            .fetch_all(&mut *tx).await?
    } else {
        Vec::new()
    };
    tx.commit().await?;
    if !percentage && mode == SeriesMode::Running {
        previous = Some(
            rows.next_if(|point| point.date < from)
                .and_then(|point| point.value)
                .unwrap_or_default(),
        );
    }
    let mut points = Vec::new();
    for date in from.iter_days().take((to - from).num_days() as usize) {
        let observed = rows
            .next_if(|point| point.date == date)
            .and_then(|point| point.value);
        let value = match (mode, percentage) {
            (SeriesMode::Daily, true) => observed,
            (SeriesMode::Daily | SeriesMode::Change, false) => Some(observed.unwrap_or_default()),
            (SeriesMode::Running, _) => {
                previous = observed.or(previous);
                previous
            }
            (SeriesMode::Change, true) => match observed {
                Some(current) => previous.replace(current).map(|old| current - old),
                None => previous.map(|_| Decimal::ZERO),
            },
        };
        points.push(Point { date, value });
    }
    Ok(Series {
        metric,
        from,
        to,
        points,
        checkpoints,
    })
}

macro_rules! counts_timeline {
    ($projection:literal) => {
        concat!("WITH running AS (
       SELECT language, occurred_at, id, (occurred_at AT TIME ZONE 'UTC')::date AS date,
              shinchoku_event_kind(source, metadata) AS kind,
              shinchoku_total(amount, shinchoku_event_kind(source, metadata))
                 OVER (PARTITION BY language ORDER BY occurred_at, id ROWS UNBOUNDED PRECEDING) AS state
       FROM events WHERE user_id = $1 AND metric = $2 AND occurred_at < $4
       AND ($5::text IS NULL OR source = $5) AND ($6::text IS NULL OR language = $6)
     )", $projection)
    };
}

// An opening bucket captures history before the range. Each language keeps
// its own running total, even when several languages are combined.
const RUNNING_COUNTS_SQL: &str = counts_timeline!(
    ", bucketed AS (
       SELECT language, occurred_at, id, state[1] AS value,
              greatest(date, ($3::timestamptz AT TIME ZONE 'UTC')::date - 1) AS date
       FROM running
     ), bucket_ends AS (
       SELECT DISTINCT ON (language, date) language, date, value
       FROM bucketed ORDER BY language, date, occurred_at DESC, id DESC
     ), changes AS (
       SELECT date, value - lag(value, 1, 0::numeric) OVER (PARTITION BY language ORDER BY date) AS delta
       FROM bucket_ends
     )
     SELECT date, sum(sum(delta)) OVER (ORDER BY date) AS value
     FROM changes GROUP BY date ORDER BY date"
);

// A standalone opening import has no checkpoint to compare against. Once a
// checkpoint exists, count only the increase actually made by later imports.
const DAILY_CHANGES_SQL: &str = counts_timeline!(
    ", changes AS (
       SELECT date, kind,
              state[1] - lag(state[1], 1, 0::numeric) OVER timeline AS delta,
              lag(state[2], 1, 0::numeric) OVER timeline AS checkpoint_seen
       FROM running
       WINDOW timeline AS (PARTITION BY language ORDER BY occurred_at, id)
     )
     SELECT date, sum(delta) AS value FROM changes
     WHERE date >= ($3::timestamptz AT TIME ZONE 'UTC')::date AND (kind <> 1 OR checkpoint_seen = 1)
     GROUP BY date ORDER BY date"
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts_follow_the_metric_unit() {
        let fractional = Decimal::new(250, 2);
        assert!(validate_amount(fractional, "count", false).is_err());
        assert!(validate_amount(fractional, "hours", false).is_ok());
        assert!(validate_amount(Decimal::ZERO, "percentage", false).is_ok());
        assert!(validate_amount(Decimal::ZERO, "hours", false).is_err());
        assert!(validate_amount(Decimal::new(101, 0), "percentage", false).is_err());
        assert!(validate_amount(Decimal::new(1, 7), "hours", false).is_err());
    }

    #[test]
    fn day_range_includes_today_by_default() {
        let today = NaiveDate::from_ymd_opt(2026, 11, 17).unwrap();
        let (from, to) = day_range(None, None, today).unwrap();
        assert_eq!(to, today.succ_opt().unwrap());
        assert_eq!((to - from).num_days(), 7);
        assert!(day_range(Some(to), Some(to), today).is_err());
    }
}
