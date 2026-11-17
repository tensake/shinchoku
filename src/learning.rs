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

pub async fn create_metric(db: &PgPool, user: Uuid, data: NewMetric) -> Result<Metric> {
    if !valid_key(&data.key)
        || data.label.trim().is_empty()
        || data.label.chars().count() > 80
        || data.label.chars().any(char::is_control)
    {
        return Err(Error::bad(
            "Use a snake_case key of up to 64 characters and a label of 1 to 80 characters",
        ));
    }
    sqlx::query_as(
        "INSERT INTO metrics (user_id, key, label, unit, kind) VALUES ($1,$2,$3,$4,'custom')
         ON CONFLICT (user_id, key) DO NOTHING RETURNING key, label, unit, kind",
    )
    .bind(user)
    .bind(data.key)
    .bind(data.label.trim())
    .bind(data.unit.as_str())
    .fetch_optional(db)
    .await?
    .ok_or_else(|| Error::conflict("A metric with that key already exists"))
}

fn valid_key(key: &str) -> bool {
    key.len() <= 64
        && key.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && key
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}

fn valid_source(source: &str) -> bool {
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

fn validate_amount(amount: Decimal, unit: &str) -> Result<()> {
    if unit == "percentage" {
        if !(Decimal::ZERO..=Decimal::ONE_HUNDRED).contains(&amount) {
            return Err(Error::bad("Percentage amounts must be between 0 and 100"));
        }
    } else if amount <= Decimal::ZERO || amount > MAX_AMOUNT {
        return Err(Error::bad("Amount must be positive and at most 1000000000"));
    }
    if amount.normalize().scale() > 6 {
        return Err(Error::bad("Amount must have at most six decimal places"));
    }
    if unit == "count" && !amount.fract().is_zero() {
        return Err(Error::bad("Count amounts must be whole numbers"));
    }
    Ok(())
}

fn validate_metadata(metadata: &Value) -> Result<()> {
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

fn validate_timestamp(at: DateTime<Utc>) -> Result<DateTime<Utc>> {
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
    let metric = metric(db, user, &data.metric).await?;
    validate_amount(data.amount, &metric.unit)?;
    let language = language(data.language.as_deref().unwrap_or(default_language))?;
    let occurred_at = data.occurred_at.map(validate_timestamp).transpose()?;

    let mut tx = db.begin().await?;
    let inserted = sqlx::query_as::<_, Event>(
        "INSERT INTO events (id,user_id,metric,amount,source,language,occurred_at,external_id,metadata)
         VALUES ($1,$2,$3,$4,$5,$6,coalesce($7,now()),$8,$9)
         ON CONFLICT (user_id, source, external_id) DO NOTHING RETURNING *"
    ).bind(Uuid::new_v4()).bind(user).bind(&data.metric).bind(data.amount).bind(&data.source)
        .bind(&language).bind(occurred_at).bind(&data.external_id).bind(&data.metadata)
        .fetch_optional(&mut *tx).await?;
    let Some(event) = inserted else {
        let event = sqlx::query_as::<_, Event>("SELECT * FROM events WHERE user_id = $1 AND source = $2 AND external_id = $3 FOR SHARE")
            .bind(user).bind(&data.source).bind(&data.external_id).fetch_optional(&mut *tx).await?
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
        tx.commit().await?;
        return Ok((event, false));
    };
    tx.commit().await?;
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
    validate_amount(amount, &unit)?;
    let metadata = data.metadata.unwrap_or(old.metadata);
    validate_metadata(&metadata)?;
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
    mut filter: Filter,
    pagination: Pagination,
) -> Result<Page> {
    let (max, offset) = pagination.bounds()?;
    filter.validate()?;
    let mut logs = sqlx::query_as(
        "SELECT * FROM events WHERE user_id = $1
           AND ($2::text IS NULL OR metric = $2) AND ($3::text IS NULL OR source = $3)
           AND ($4::text IS NULL OR language = $4)
           AND ($5::timestamptz IS NULL OR occurred_at >= $5) AND ($6::timestamptz IS NULL OR occurred_at < $6)
         ORDER BY occurred_at DESC, id DESC LIMIT $7 OFFSET $8"
    ).bind(user).bind(&filter.metric).bind(&filter.source).bind(&filter.language).bind(filter.start())
        .bind(filter.end()).bind(max + 1).bind(offset).fetch_all(db).await?;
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
    Ok(sqlx::query_as(
        "WITH filtered AS (
           SELECT e.metric, e.amount, e.occurred_at, e.id, m.unit
           FROM events e JOIN metrics m ON (m.user_id, m.key) = (e.user_id, e.metric)
           WHERE e.user_id = $1 AND ($2::text IS NULL OR e.metric = $2)
             AND ($3::text IS NULL OR e.source = $3) AND ($4::text IS NULL OR e.language = $4)
             AND ($5::timestamptz IS NULL OR e.occurred_at >= $5)
             AND ($6::timestamptz IS NULL OR e.occurred_at < $6)
         ), aggregates AS (
           SELECT metric, sum(amount) FILTER (WHERE unit <> 'percentage') AS total, count(*) AS events
           FROM filtered GROUP BY metric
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
        .fetch_all(db).await?)
}

#[derive(Serialize, FromRow)]
pub struct Point {
    pub date: NaiveDate,
    pub value: Option<Decimal>,
}

#[derive(Serialize)]
pub struct Series {
    pub metric: Metric,
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub points: Vec<Point>,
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

pub async fn series(db: &PgPool, user: Uuid, mut filter: Filter) -> Result<Series> {
    filter.validate()?;
    let key = filter
        .metric
        .as_deref()
        .ok_or_else(|| Error::bad("A metric is required"))?;
    let metric = metric(db, user, key).await?;
    let (from, to) = day_range(filter.from, filter.to, Utc::now().date_naive())?;
    let sql = if metric.unit == "percentage" {
        "SELECT DISTINCT ON (date) (occurred_at AT TIME ZONE 'UTC')::date AS date, amount AS value
         FROM events WHERE user_id = $1 AND metric = $2 AND occurred_at >= $3 AND occurred_at < $4
         AND ($5::text IS NULL OR source = $5) AND ($6::text IS NULL OR language = $6)
         ORDER BY date, occurred_at DESC, id DESC"
    } else {
        "SELECT (occurred_at AT TIME ZONE 'UTC')::date AS date, sum(amount) AS value FROM events
         WHERE user_id = $1 AND metric = $2 AND occurred_at >= $3 AND occurred_at < $4
         AND ($5::text IS NULL OR source = $5) AND ($6::text IS NULL OR language = $6)
         GROUP BY date ORDER BY date"
    };
    let rows = sqlx::query_as::<_, Point>(sql)
        .bind(user)
        .bind(key)
        .bind(midnight(from))
        .bind(midnight(to))
        .bind(&filter.source)
        .bind(&filter.language)
        .fetch_all(db)
        .await?;
    let mut rows = rows.into_iter().peekable();
    let mut points = Vec::new();
    for date in from.iter_days().take((to - from).num_days() as usize) {
        let point = if rows.peek().is_some_and(|point| point.date == date) {
            rows.next().unwrap()
        } else {
            Point {
                date,
                value: (metric.unit != "percentage").then_some(Decimal::ZERO),
            }
        };
        points.push(point);
    }
    Ok(Series {
        metric,
        from,
        to,
        points,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts_follow_the_metric_unit() {
        let fractional = Decimal::new(250, 2);
        assert!(validate_amount(fractional, "count").is_err());
        assert!(validate_amount(fractional, "hours").is_ok());
        assert!(validate_amount(Decimal::ZERO, "percentage").is_ok());
        assert!(validate_amount(Decimal::ZERO, "hours").is_err());
        assert!(validate_amount(Decimal::new(101, 0), "percentage").is_err());
        assert!(validate_amount(Decimal::new(1, 7), "hours").is_err());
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
