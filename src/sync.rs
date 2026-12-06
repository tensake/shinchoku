use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::error::{Error, Result};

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
    payload: Value,
    updated_at: DateTime<Utc>,
}

pub async fn pull(db: &PgPool, user: Uuid, client: &str, since: i64) -> Result<PullResponse> {
    if !valid_segment(client) {
        return Err(Error::bad("Invalid sync client."));
    }
    let rows: Vec<SyncRow> = sqlx::query_as(
        "SELECT category, revision, payload, updated_at
         FROM client_sync_state
         WHERE user_id = $1 AND client = $2
         ORDER BY category",
    )
    .bind(user)
    .bind(client)
    .fetch_all(db)
    .await?;

    let mut latest_revision = 0_i64;
    let mut categories = BTreeMap::new();
    for row in rows {
        latest_revision = latest_revision.max(row.revision);
        if row.revision > since {
            categories.insert(
                row.category,
                CategorySnapshot {
                    revision: row.revision,
                    updated_at: row.updated_at,
                    payload: row.payload,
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
    payload: Value,
) -> Result<PushResponse> {
    if !valid_segment(client) || !valid_segment(category) {
        return Err(Error::bad("Invalid sync client or category."));
    }
    if !payload.is_object() {
        return Err(Error::bad("Sync payload must be a JSON object."));
    }
    let (revision, updated_at): (i64, DateTime<Utc>) = sqlx::query_as(
        "INSERT INTO client_sync_state (user_id, client, category, revision, payload, updated_at)
         VALUES ($1, $2, $3, 1, $4, now())
         ON CONFLICT (user_id, client, category) DO UPDATE
           SET revision = client_sync_state.revision + 1,
               payload = EXCLUDED.payload,
               updated_at = now()
         RETURNING revision, updated_at",
    )
    .bind(user)
    .bind(client)
    .bind(category)
    .bind(payload)
    .fetch_one(db)
    .await?;

    Ok(PushResponse {
        category: category.to_owned(),
        revision,
        updated_at,
    })
}
