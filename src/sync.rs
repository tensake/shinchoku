use axum::{
    body::{Body, Bytes},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Utc};
use futures_util::{TryStreamExt, stream};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use sqlx::{Connection, FromRow, PgPool};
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
    // Snapshots are opaque: keep validated JSON instead of allocating a
    // separate tree of maps, arrays and strings for every category.
    pub payload: Box<RawValue>,
}

#[derive(Serialize)]
struct CategorySnapshot {
    revision: i64,
    updated_at: DateTime<Utc>,
    payload: Box<RawValue>,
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
    payload: Option<Box<RawValue>>,
    updated_at: DateTime<Utc>,
}

pub async fn pull(db: &PgPool, user: Uuid, client: &str, since: i64) -> Result<Response> {
    if !valid_segment(client) {
        return Err(Error::bad("Invalid sync client."));
    }
    let mut rows = sqlx::query_as::<_, SyncRow>(
        "SELECT category, revision, CASE WHEN revision > $3 THEN payload END AS payload, updated_at
         FROM client_sync_state
         WHERE user_id = $1 AND client = $2 ORDER BY category",
    )
    .bind(user)
    .bind(client)
    .bind(since)
    .fetch(db);

    // Encode one category at a time. Release the connection before sending
    // to a slow client, without building another combined JSON buffer.
    let mut latest_revision = 0_i64;
    let mut chunks = vec![Bytes::from_static(br#"{"categories":{"#)];
    while let Some(row) = rows.try_next().await? {
        latest_revision = latest_revision.max(row.revision);
        if let Some(payload) = row.payload {
            let mut chunk = Vec::with_capacity(payload.get().len() + 160);
            if chunks.len() > 1 {
                chunk.push(b',');
            }
            serde_json::to_writer(&mut chunk, &row.category).map_err(Error::internal)?;
            chunk.push(b':');
            let snapshot = CategorySnapshot {
                revision: row.revision,
                updated_at: row.updated_at,
                payload,
            };
            serde_json::to_writer(&mut chunk, &snapshot).map_err(Error::internal)?;
            chunks.push(Bytes::from(chunk));
        }
    }
    chunks.push(Bytes::from(format!(
        "}},\"latest_revision\":{latest_revision}}}"
    )));
    Ok((
        [(header::CONTENT_TYPE, "application/json")],
        Body::from_stream(stream::iter(
            chunks.into_iter().map(Ok::<_, std::convert::Infallible>),
        )),
    )
        .into_response())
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
    if !request.payload.get().starts_with('{') {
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
    .await
    .map_err(|error| match &error {
        sqlx::Error::Database(db)
            if matches!(db.code().as_deref(), Some("22P02" | "22P05" | "22003")) =>
        {
            Error::bad("Invalid sync payload.")
        }
        _ => Error::from(error),
    })?
    .ok_or_else(|| Error::new(StatusCode::PAYLOAD_TOO_LARGE, "Sync payload exceeds 2 MiB."))?;
    // Don't keep a multi-MiB write buffer on every pooled connection.
    tx.shrink_buffers();
    tx.commit().await?;

    Ok(PushResponse {
        category: category.to_owned(),
        revision,
        updated_at,
    })
}
