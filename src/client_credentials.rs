use axum::{
    Json,
    extract::{Query, State},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    App, auth,
    auth::{Basic, Identity},
    error::{Error, Result},
};

#[derive(Deserialize)]
pub struct Lookup {
    username: String,
}

#[derive(Serialize)]
pub struct Mode {
    salt: Option<String>,
}

pub async fn mode(State(app): State<App>, Query(query): Query<Lookup>) -> Result<Json<Mode>> {
    let salt = sqlx::query_scalar::<_, Option<String>>(
        "SELECT client_salt FROM accounts WHERE username = $1",
    )
    .bind(query.username)
    .fetch_optional(&app.db)
    .await?
    .flatten();
    Ok(Json(Mode { salt }))
}

#[derive(Serialize)]
pub struct WrappedKey {
    pub salt: String,
    pub nonce: String,
    pub ciphertext: String,
    pub enabled: bool,
}

pub async fn wrapped_key(app: &App, user: Uuid) -> Result<WrappedKey> {
    let (salt, nonce, ciphertext, enabled) = sqlx::query_as(
        "SELECT client_salt, log_key_nonce, wrapped_log_key, private_logs_enabled
         FROM accounts WHERE id = $1 AND client_salt IS NOT NULL",
    )
    .bind(user)
    .fetch_optional(&app.db)
    .await?
    .ok_or_else(Error::missing)?;
    Ok(WrappedKey {
        salt,
        nonce,
        ciphertext,
        enabled,
    })
}

pub async fn unlock(State(app): State<App>, Basic(identity): Basic) -> Result<Json<WrappedKey>> {
    identity.active()?;
    Ok(Json(wrapped_key(&app, identity.user.id).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Configure {
    salt: String,
    nonce: String,
    ciphertext: String,
    credential: String,
    pub current_credential: Option<String>,
    pub enable: bool,
}

pub async fn configure(app: &App, identity: &Identity, value: Configure) -> Result<Identity> {
    let fixed = |value: &str, size: usize| {
        value.len() == 4 * size.div_ceil(3)
            && STANDARD
                .decode(value)
                .is_ok_and(|bytes| bytes.len() == size)
    };
    if !fixed(&value.salt, 16_usize)
        || !fixed(&value.nonce, 12)
        || !fixed(&value.ciphertext, 48)
        || !auth::is_client_credential(&value.credential)
    {
        return Err(Error::bad("Invalid client encryption credentials"));
    }

    let _permit = app.hash_slots.acquire().await.map_err(Error::internal)?;
    let hash = auth::hash_password(value.credential).await?;
    let mut tx = app.db.begin().await?;
    let result = sqlx::query(
        "UPDATE accounts
         SET client_salt = $1, log_key_nonce = $2, wrapped_log_key = $3, password_hash = $4,
             credential_version = credential_version + 1, private_logs_enabled = $5
         WHERE id = $6 AND credential_version = $7",
    )
    .bind(value.salt)
    .bind(value.nonce)
    .bind(value.ciphertext)
    .bind(hash)
    .bind(value.enable)
    .bind(identity.user.id)
    .bind(identity.user.credential_version)
    .execute(&mut *tx)
    .await?;
    if result.rows_affected() != 1 {
        return Err(Error::unauthorized());
    }
    sqlx::query("DELETE FROM sessions WHERE user_id = $1")
        .bind(identity.user.id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Identity {
        user: auth::profile(app, identity.user.id).await?,
        recovery: false,
    })
}
