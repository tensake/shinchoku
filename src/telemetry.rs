use chrono::{DateTime, Days, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{FromRow, PgPool, Postgres, QueryBuilder, types::Json};
use uuid::Uuid;

use crate::{
    error::{Error, Result},
    learning::{self, Pagination},
};

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Resource {
    pub title: String,
    pub kind: Option<String>,
    pub id: Option<String>,
    pub position_ms: Option<i64>,
}

#[derive(Debug, Deserialize, FromRow, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub client: String,
    pub kind: String,
    pub language: Option<String>,
    pub occurred_at: DateTime<Utc>,
    pub duration_ms: Option<i64>,
    pub resource: Option<Json<Resource>>,
    pub term: Option<String>,
    pub external_id: Option<String>,
    #[serde(default = "empty_metadata")]
    pub metadata: Value,
}

fn empty_metadata() -> Value {
    json!({})
}

fn check_text(value: &str, max: usize, name: &str) -> Result<()> {
    if value.trim().is_empty() || value.chars().count() > max || value.chars().any(char::is_control)
    {
        return Err(Error::bad(format!(
            "{name} must be 1 to {max} characters without control characters"
        )));
    }
    Ok(())
}

impl Input {
    fn validate(&mut self, default_language: &str) -> Result<()> {
        if !learning::valid_source(&self.client) {
            return Err(Error::bad(
                "Use a lowercase client key of up to 64 characters",
            ));
        }
        if !learning::valid_key(&self.kind) {
            return Err(Error::bad(
                "Use a snake_case event kind of up to 64 characters",
            ));
        }
        self.language = Some(learning::language(
            self.language.as_deref().unwrap_or(default_language),
        )?);
        self.occurred_at = learning::validate_timestamp(self.occurred_at)?;
        if self
            .duration_ms
            .is_some_and(|ms| !(0..=604_800_000).contains(&ms))
        {
            return Err(Error::bad("Duration must be 0 to 604800000 milliseconds"));
        }
        if matches!(self.kind.as_str(), "pause" | "activity") && self.duration_ms.is_none() {
            return Err(Error::bad("Pause and activity events require duration_ms"));
        }
        if self.kind == "term_mined" && self.term.is_none() {
            return Err(Error::bad("term_mined events require a term"));
        }
        if let Some(term) = &self.term {
            check_text(term, 200, "Term")?;
        }
        if let Some(id) = &self.external_id {
            check_text(id, 200, "External ID")?;
        }
        if let Some(resource) = &self.resource {
            check_text(&resource.title, 300, "Resource title")?;
            if let Some(id) = &resource.id {
                check_text(id, 200, "Resource ID")?;
            }
            if resource
                .kind
                .as_ref()
                .is_some_and(|kind| !learning::valid_key(kind))
            {
                return Err(Error::bad(
                    "Use a snake_case resource kind of up to 64 characters",
                ));
            }
            if resource
                .position_ms
                .is_some_and(|ms| !(0..=9_007_199_254_740_991).contains(&ms))
            {
                return Err(Error::bad(
                    "Resource position must be a nonnegative safe integer",
                ));
            }
        }
        learning::validate_metadata(&self.metadata)
    }
}

#[derive(FromRow, Serialize)]
pub struct Event {
    pub id: Uuid,
    pub created_at: DateTime<Utc>,
    #[sqlx(flatten)]
    #[serde(flatten)]
    pub data: Input,
}

pub async fn add(
    db: &PgPool,
    user: Uuid,
    default_language: &str,
    mut data: Input,
) -> Result<(Event, bool)> {
    let explicit_language = data.language.is_some();
    data.validate(default_language)?;
    let mut tx = db.begin().await?;
    crate::private_logs::require_plaintext(&mut tx, user).await?;
    let event = sqlx::query_as::<_, Event>(
        "INSERT INTO telemetry_events
           (id, user_id, client, kind, language, occurred_at, duration_ms, resource, term, external_id, metadata)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)
         ON CONFLICT (user_id, client, external_id) DO NOTHING RETURNING *",
    ).bind(Uuid::new_v4()).bind(user).bind(&data.client).bind(&data.kind).bind(&data.language)
        .bind(data.occurred_at).bind(data.duration_ms).bind(&data.resource).bind(&data.term)
        .bind(&data.external_id).bind(&data.metadata).fetch_optional(&mut *tx).await?;
    let (event, created) = match event {
        Some(event) => (event, true),
        None => {
            let existing = sqlx::query_as::<_, Event>(
                "SELECT * FROM telemetry_events WHERE user_id = $1 AND client = $2 AND external_id = $3 FOR SHARE"
            ).bind(user).bind(&data.client).bind(&data.external_id).fetch_optional(&mut *tx).await?
                .ok_or_else(|| Error::conflict("The event changed concurrently. Retry the request."))?;
            if !explicit_language {
                data.language.clone_from(&existing.data.language);
            }
            if data != existing.data {
                return Err(Error::conflict(
                    "This client and external ID already identify a different event",
                ));
            }
            (existing, false)
        }
    };
    tx.commit().await?;
    Ok((event, created))
}

pub async fn get(db: &PgPool, user: Uuid, id: Uuid) -> Result<Event> {
    sqlx::query_as("SELECT * FROM telemetry_events WHERE user_id = $1 AND id = $2")
        .bind(user)
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or_else(Error::missing)
}

pub async fn delete(db: &PgPool, user: Uuid, id: Uuid) -> Result<()> {
    let result = sqlx::query("DELETE FROM telemetry_events WHERE user_id = $1 AND id = $2")
        .bind(user)
        .bind(id)
        .execute(db)
        .await?;
    if result.rows_affected() == 0 {
        return Err(Error::missing());
    }
    Ok(())
}

#[derive(Default, Clone, Deserialize, Serialize)]
pub struct Filter {
    pub client: Option<String>,
    pub kind: Option<String>,
    pub language: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub resource_id: Option<String>,
    pub resource_title: Option<String>,
    pub resource_kind: Option<String>,
    pub anime_key: Option<String>,
    pub session_id: Option<String>,
    pub genre: Option<String>,
}

pub struct Scope {
    pub filter: Filter,
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
}

impl Filter {
    pub fn scope(mut self, summary: bool) -> Result<Scope> {
        for value in [
            &mut self.client,
            &mut self.kind,
            &mut self.language,
            &mut self.from,
            &mut self.to,
            &mut self.resource_id,
            &mut self.resource_title,
            &mut self.resource_kind,
            &mut self.anime_key,
            &mut self.session_id,
            &mut self.genre,
        ] {
            if value.as_ref().is_some_and(String::is_empty) {
                *value = None;
            }
        }
        let mut date_filter = learning::Filter {
            source: self.client.clone(),
            language: self.language.clone(),
            from: parse_date(self.from.as_deref())?,
            to: parse_date(self.to.as_deref())?,
            ..learning::Filter::default()
        };
        if summary {
            let end = date_filter
                .to
                .unwrap_or_else(|| Utc::now().date_naive().succ_opt().expect("valid UTC date"));
            date_filter.from = date_filter
                .from
                .or_else(|| end.checked_sub_days(Days::new(30)));
            date_filter.to = Some(end);
        }
        date_filter.validate()?;
        if self
            .kind
            .as_ref()
            .is_some_and(|kind| !learning::valid_key(kind))
        {
            return Err(Error::bad("Invalid telemetry kind filter"));
        }
        if let Some(id) = &self.resource_id {
            check_text(id, 200, "Resource ID")?;
        }
        if self
            .resource_kind
            .as_ref()
            .is_some_and(|kind| !learning::valid_key(kind))
        {
            return Err(Error::bad("Invalid resource kind filter"));
        }
        if let Some(title) = &self.resource_title {
            check_text(title, 300, "Resource title")?;
        }
        for (value, limit, field) in [
            (&self.anime_key, 600, "Anime key"),
            (&self.session_id, 64, "Session ID"),
            (&self.genre, 80, "Genre"),
        ] {
            if let Some(value) = value {
                check_text(value, limit, field)?;
            }
        }
        self.language = date_filter.language;
        self.from = date_filter.from.map(|date| date.to_string());
        self.to = date_filter.to.map(|date| date.to_string());
        Ok(Scope {
            filter: self,
            from: date_filter.from,
            to: date_filter.to,
        })
    }
}

fn parse_date(value: Option<&str>) -> Result<Option<NaiveDate>> {
    value
        .map(|date| {
            date.parse()
                .map_err(|_| Error::bad("Use dates in YYYY-MM-DD format"))
        })
        .transpose()
}

impl Scope {
    fn apply(&self, query: &mut QueryBuilder<Postgres>, user: Uuid) {
        query.push(" WHERE user_id = ").push_bind(user);
        for (condition, value) in [
            (" AND client = ", &self.filter.client),
            (" AND kind = ", &self.filter.kind),
            (" AND language = ", &self.filter.language),
            (" AND resource->>'id' = ", &self.filter.resource_id),
            (" AND resource->>'title' = ", &self.filter.resource_title),
            (" AND resource->>'kind' = ", &self.filter.resource_kind),
            (" AND metadata->>'anime_key' = ", &self.filter.anime_key),
            (" AND metadata->>'session_id' = ", &self.filter.session_id),
            (" AND (metadata->'genres') ? ", &self.filter.genre),
        ] {
            if let Some(value) = value {
                query.push(condition).push_bind(value.clone());
            }
        }
        for (condition, date) in [
            (" AND occurred_at >= ", self.from),
            (" AND occurred_at < ", self.to),
        ] {
            if let Some(date) = date {
                query
                    .push(condition)
                    .push_bind(date.and_hms_opt(0, 0, 0).expect("valid midnight").and_utc());
            }
        }
    }
}

#[derive(Serialize)]
pub struct Page {
    pub events: Vec<Event>,
    pub max: i64,
    pub offset: i64,
    pub next_offset: Option<i64>,
}

pub async fn list(db: &PgPool, user: Uuid, scope: &Scope, pagination: Pagination) -> Result<Page> {
    let (max, offset) = pagination.bounds()?;
    let mut query = QueryBuilder::new("SELECT * FROM telemetry_events");
    scope.apply(&mut query, user);
    query
        .push(" ORDER BY occurred_at DESC, id DESC LIMIT ")
        .push_bind(max + 1)
        .push(" OFFSET ")
        .push_bind(offset);
    let mut events: Vec<Event> = query.build_query_as().fetch_all(db).await?;
    let next_offset = (events.len() > max as usize).then_some(offset + max);
    events.truncate(max as usize);
    Ok(Page {
        events,
        max,
        offset,
        next_offset,
    })
}

#[derive(FromRow, Serialize)]
pub struct Counts {
    pub event_count: i64,
    pub active_ms: i64,
    pub pause_count: i64,
    pub paused_ms: i64,
    pub terms_mined: i64,
}

#[derive(FromRow, Serialize)]
pub struct ClientStats {
    pub client: String,
    #[sqlx(flatten)]
    #[serde(flatten)]
    pub counts: Counts,
}

#[derive(FromRow, Serialize)]
pub struct ResourceStats {
    pub client: String,
    pub resource_id: Option<String>,
    pub resource_kind: Option<String>,
    pub title: String,
    #[sqlx(flatten)]
    #[serde(flatten)]
    pub counts: Counts,
}

#[derive(Serialize)]
pub struct Summary {
    pub filters: Filter,
    pub totals: Counts,
    pub clients: Vec<ClientStats>,
    pub resources: Vec<ResourceStats>,
}

const COUNTS: &str = "
    count(*) AS event_count,
    coalesce(sum(duration_ms) FILTER (WHERE kind = 'activity'), 0)::bigint AS active_ms,
    count(*) FILTER (WHERE kind = 'pause') AS pause_count,
    coalesce(sum(duration_ms) FILTER (WHERE kind = 'pause'), 0)::bigint AS paused_ms,
    count(*) FILTER (WHERE kind = 'term_mined') AS terms_mined";

pub async fn summary(db: &PgPool, user: Uuid, scope: &Scope) -> Result<Summary> {
    let mut tx = db.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *tx)
        .await?;

    let mut totals = QueryBuilder::new("SELECT ");
    totals.push(COUNTS).push(" FROM telemetry_events");
    scope.apply(&mut totals, user);
    let totals = totals.build_query_as().fetch_one(&mut *tx).await?;

    let mut clients = QueryBuilder::new("SELECT client, ");
    clients.push(COUNTS).push(" FROM telemetry_events");
    scope.apply(&mut clients, user);
    clients.push(" GROUP BY client ORDER BY active_ms DESC, event_count DESC, client LIMIT 20");
    let clients = clients.build_query_as().fetch_all(&mut *tx).await?;

    let mut resources = QueryBuilder::new(
        "WITH matching AS (
           SELECT client, kind, duration_ms, occurred_at, id,
                  resource->>'id' AS resource_id, resource->>'kind' AS resource_kind,
                  resource->>'title' AS title
           FROM telemetry_events",
    );
    scope.apply(&mut resources, user);
    resources.push(
        " AND resource IS NOT NULL
         ), labeled AS (
           SELECT *, first_value(title) OVER (
             PARTITION BY client, resource_kind, resource_id, CASE WHEN resource_id IS NULL THEN title END
             ORDER BY occurred_at DESC, id DESC
           ) AS latest_title
           FROM matching
         )
         SELECT client, resource_id, resource_kind, latest_title AS title, ",
    ).push(COUNTS).push(
        " FROM labeled GROUP BY client, resource_kind, resource_id, latest_title
          ORDER BY active_ms DESC, event_count DESC, client, title, resource_kind, resource_id LIMIT 20",
    );
    let resources = resources.build_query_as().fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Summary {
        filters: scope.filter.clone(),
        totals,
        clients,
        resources,
    })
}
