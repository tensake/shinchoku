use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use crate::error::{Error, Result};

pub async fn has_entries(db: &PgPool, user: Uuid) -> Result<bool> {
    Ok(
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM private_logs WHERE user_id=$1)")
            .bind(user)
            .fetch_one(db)
            .await?,
    )
}

async fn locked_mode(conn: &mut PgConnection, user: Uuid) -> Result<bool> {
    Ok(
        sqlx::query_scalar("SELECT private_logs_enabled FROM accounts WHERE id=$1 FOR SHARE")
            .bind(user)
            .fetch_one(conn)
            .await?,
    )
}

pub async fn set_enabled(db: &PgPool, user: Uuid, enabled: bool) -> Result<()> {
    sqlx::query("UPDATE accounts SET private_logs_enabled=$2 WHERE id=$1")
        .bind(user)
        .bind(enabled)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn require_plaintext(conn: &mut PgConnection, user: Uuid) -> Result<()> {
    if locked_mode(conn, user).await? {
        return Err(Error::conflict(
            "Private logs are enabled. Encrypt new records before upload.",
        ));
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    version: u8,
    external_id: String,
    nonce: String,
    ciphertext: String,
}

#[derive(FromRow, Serialize)]
pub struct Record {
    pub id: Uuid,
    pub external_id: String,
    pub nonce: String,
    pub ciphertext: String,
    pub created_at: DateTime<Utc>,
}

pub async fn add(db: &PgPool, user: Uuid, data: Input) -> Result<Uuid> {
    let mut tx = db.begin().await?;
    let id = add_in(&mut tx, user, data).await?;
    tx.commit().await?;
    Ok(id)
}

pub(crate) async fn add_in(conn: &mut PgConnection, user: Uuid, data: Input) -> Result<Uuid> {
    if data.version != 1
        || data.external_id.is_empty()
        || data.external_id.len() > 80
        || !data
            .external_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        || data.nonce.len() != 16
        || STANDARD.decode(&data.nonce).is_err()
        || !(24..=90_000).contains(&data.ciphertext.len())
        || STANDARD.decode(&data.ciphertext).is_err()
    {
        return Err(Error::bad("Invalid encrypted log"));
    }
    if !locked_mode(conn, user).await? {
        return Err(Error::conflict(
            "Enable private logs before uploading encrypted records.",
        ));
    }
    let created = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO private_logs(id,user_id,external_id,nonce,ciphertext)
         VALUES ($1,$2,$3,$4,$5) ON CONFLICT (user_id,external_id) DO NOTHING RETURNING id",
    )
    .bind(Uuid::new_v4())
    .bind(user)
    .bind(&data.external_id)
    .bind(data.nonce)
    .bind(data.ciphertext)
    .fetch_optional(&mut *conn)
    .await?;
    let id = match created {
        Some(id) => id,
        None => {
            sqlx::query_scalar("SELECT id FROM private_logs WHERE user_id=$1 AND external_id=$2")
                .bind(user)
                .bind(data.external_id)
                .fetch_one(&mut *conn)
                .await?
        }
    };
    Ok(id)
}

pub async fn list(
    db: &PgPool,
    user: Uuid,
    pagination: crate::learning::Pagination,
) -> Result<Vec<Record>> {
    let (max, offset) = pagination.bounds()?;
    Ok(sqlx::query_as(
        "SELECT id, external_id, nonce, ciphertext, created_at FROM private_logs
        WHERE user_id=$1 ORDER BY created_at DESC,id DESC LIMIT $2 OFFSET $3",
    )
    .bind(user)
    .bind(max)
    .bind(offset)
    .fetch_all(db)
    .await?)
}

pub async fn delete(db: &PgPool, user: Uuid, id: Uuid) -> Result<()> {
    let result = sqlx::query("DELETE FROM private_logs WHERE user_id=$1 AND id=$2")
        .bind(user)
        .bind(id)
        .execute(db)
        .await?;
    if result.rows_affected() == 0 {
        return Err(Error::missing());
    }
    Ok(())
}
