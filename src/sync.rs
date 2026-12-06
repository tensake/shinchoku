use std::collections::BTreeMap;

use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::error::{Error, Result};

pub(crate) const MAX_PAYLOAD_BYTES: i32 = 2 * 1024 * 1024;
const MAX_CATEGORIES_PER_ACCOUNT: i64 = 16;

fn valid_segment(value: &str) -> bool {
    (1..=32).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PullQuery {
    #[serde(default)]
    pub since: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PushRequest {
    pub expected_revision: i64,
    pub payload: Value,
}

#[derive(Serialize)]
pub struct CategorySnapshot {
    pub revision: i64,
    pub updated_at: DateTime<Utc>,
    pub payload: Value,
}

#[derive(Serialize)]
pub struct PullResponse {
    pub latest_revision: i64,
    pub categories: BTreeMap<String, CategorySnapshot>,
}

#[derive(Serialize)]
pub struct PushResponse {
    pub category: String,
    pub revision: i64,
    pub updated_at: DateTime<Utc>,
}

#[derive(FromRow)]
struct SyncRow {
    category: String,
    revision: i64,
    payload: Option<Value>,
    updated_at: DateTime<Utc>,
}

pub async fn pull(db: &PgPool, user: Uuid, client: &str, since: i64) -> Result<PullResponse> {
    if !valid_segment(client) {
        return Err(Error::bad("Invalid sync client."));
    }
    let rows: Vec<SyncRow> = sqlx::query_as(
        "SELECT category, revision, CASE WHEN revision > $3 THEN payload END AS payload, updated_at
         FROM client_sync_state
         WHERE user_id = $1 AND client = $2",
    )
    .bind(user)
    .bind(client)
    .bind(since)
    .fetch_all(db)
    .await?;

    let mut latest_revision = 0_i64;
    let mut categories = BTreeMap::new();
    for row in rows {
        latest_revision = latest_revision.max(row.revision);
        if let Some(payload) = row.payload {
            categories.insert(
                row.category,
                CategorySnapshot {
                    revision: row.revision,
                    updated_at: row.updated_at,
                    payload,
                },
            );
        }
    }
    Ok(PullResponse {
        latest_revision,
        categories,
    })
}

pub async fn push(
    db: &PgPool,
    user: Uuid,
    client: &str,
    category: &str,
    request: PushRequest,
) -> Result<PushResponse> {
    if !valid_segment(client) || !valid_segment(category) {
        return Err(Error::bad("Invalid sync client or category."));
    }
    if request.expected_revision < 0 {
        return Err(Error::bad("Expected revision must be nonnegative."));
    }
    if !request.payload.is_object() {
        return Err(Error::bad("Sync payload must be a JSON object."));
    }

    let mut tx = db.begin().await?;
    // Serialize writes for this account so revisions become visible in order and
    // concurrent category creation cannot exceed the account's quota.
    sqlx::query_scalar::<_, Uuid>("SELECT id FROM accounts WHERE id = $1 FOR NO KEY UPDATE")
        .bind(user)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(Error::unauthorized)?;
    let (latest_revision, category_revision, category_count): (i64, i64, i64) = sqlx::query_as(
        "SELECT COALESCE(MAX(revision) FILTER (WHERE client = $2), 0),
                COALESCE(MAX(revision) FILTER (WHERE client = $2 AND category = $3), 0),
                COUNT(*)
         FROM client_sync_state WHERE user_id = $1",
    )
    .bind(user)
    .bind(client)
    .bind(category)
    .fetch_one(&mut *tx)
    .await?;
    if request.expected_revision != category_revision {
        return Err(Error::conflict(
            "Sync category has changed. Pull before retrying.",
        ));
    }
    if category_revision == 0 && category_count >= MAX_CATEGORIES_PER_ACCOUNT {
        return Err(Error::conflict(
            "Sync category limit reached for this account.",
        ));
    }

    let revision = latest_revision + 1;
    let updated_at: DateTime<Utc> = sqlx::query_scalar(
        "INSERT INTO client_sync_state (user_id, client, category, revision, payload, updated_at)
         SELECT $1, $2, $3, $4, $5::jsonb, now()
         WHERE octet_length($5::jsonb::text) <= $6
         ON CONFLICT (user_id, client, category) DO UPDATE
           SET revision = EXCLUDED.revision,
               payload = EXCLUDED.payload,
               updated_at = EXCLUDED.updated_at
         RETURNING updated_at",
    )
    .bind(user)
    .bind(client)
    .bind(category)
    .bind(revision)
    .bind(request.payload)
    .bind(MAX_PAYLOAD_BYTES)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| Error::new(StatusCode::PAYLOAD_TOO_LARGE, "Sync payload exceeds 2 MiB."))?;
    tx.commit().await?;

    Ok(PushResponse {
        category: category.to_owned(),
        revision,
        updated_at,
    })
}
