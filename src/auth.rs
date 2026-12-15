use std::{
    net::{IpAddr, SocketAddr},
    sync::Arc,
};

use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use axum::{
    extract::{ConnectInfo, FromRequestParts},
    http::{HeaderMap, header, request::Parts},
};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use chrono::{DateTime, Utc};
use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::{FromRow, PgConnection};
use tokio::sync::Semaphore;
use uuid::Uuid;

use crate::{
    App,
    error::{Error, Result},
    learning,
};

const FAILURE_LIMIT: i64 = 10;
const SESSION_SECONDS: u64 = 7 * 24 * 3600;
const ADMIN: &str = "admin";
// Each Argon2 operation needs 19 MiB. Acquire before opening a transaction
// and move the permit into the blocking task so cancellation can't release it early.
static HASH_SLOT: Semaphore = Semaphore::const_new(1);

#[derive(Clone, Serialize, FromRow)]
pub struct Profile {
    pub id: Uuid,
    pub username: String,
    pub display_name: String,
    pub is_admin: bool,
    pub must_change_password: bool,
    pub theme: String,
    pub language: String,
    pub progress_preset: String,
    pub public_share: bool,
    pub private_logs_enabled: bool,
    pub learning_data_revision: i64,
    #[serde(skip)]
    pub client_salt: Option<String>,
    pub created_at: DateTime<Utc>,
    #[serde(skip)]
    pub credential_version: i64,
}

pub struct Identity {
    pub user: Profile,
    pub recovery: bool,
}

impl Identity {
    pub fn active(&self) -> Result<()> {
        if self.recovery || self.user.must_change_password {
            return Err(Error::forbidden(
                "Change your temporary password before continuing",
            ));
        }
        Ok(())
    }

    pub fn admin(&self) -> Result<()> {
        self.active()?;
        if !self.user.is_admin {
            return Err(Error::forbidden("Administrator access is required"));
        }
        Ok(())
    }
}

#[derive(FromRow)]
struct Account {
    #[sqlx(flatten)]
    profile: Profile,
    password_hash: String,
}

#[derive(FromRow)]
struct Session {
    #[sqlx(flatten)]
    profile: Profile,
    recovery: bool,
}

pub struct Basic(pub Identity);
pub struct Web(pub Option<Identity>);

impl FromRequestParts<App> for Basic {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self> {
        let (ip, username, password) = basic_credentials(app, parts)?;
        authenticate(app, ip, &username, password).await.map(Self)
    }
}

pub(crate) fn basic_credentials(app: &App, parts: &Parts) -> Result<(IpAddr, String, String)> {
    if !parts.method.is_safe() {
        check_origin(app, &parts.headers, false)?;
    }
    let (username, password) = parse_basic(&parts.headers).ok_or_else(Error::unauthorized)?;
    let ip = request_ip(
        app,
        &parts.headers,
        parts.extensions.get::<ConnectInfo<SocketAddr>>(),
    )?;
    Ok((ip, username, password))
}

impl FromRequestParts<App> for Web {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self> {
        if !parts.method.is_safe() {
            check_origin(app, &parts.headers, true)?;
        }
        let Some(token) = session_token(app, &parts.headers) else {
            return Ok(Self(None));
        };
        let session = sqlx::query_as::<_, Session>(
            "SELECT a.*, s.recovery FROM sessions s JOIN accounts a ON a.id = s.user_id
             WHERE s.token_hash = $1 AND s.expires_at > now() AND s.credential_version = a.credential_version"
        ).bind(token).fetch_optional(&app.db).await?;
        Ok(Self(session.and_then(|s| {
            if s.recovery && app.recovery_hash.is_none() {
                return None;
            }
            Some(Identity {
                user: s.profile,
                recovery: s.recovery,
            })
        })))
    }
}

pub fn check_origin(app: &App, headers: &HeaderMap, required: bool) -> Result<()> {
    let origin = headers.get(header::ORIGIN);
    let wrong_origin = match origin {
        Some(value) => value.as_bytes() != app.origin.as_bytes(),
        None => required,
    };
    let external_browser = headers
        .get("sec-fetch-site")
        .is_some_and(|value| value == "cross-site" || value == "same-site");
    if wrong_origin || external_browser {
        return Err(Error::forbidden(
            "This action requires a same-origin request",
        ));
    }
    Ok(())
}

pub fn request_ip(
    app: &App,
    headers: &HeaderMap,
    peer: Option<&ConnectInfo<SocketAddr>>,
) -> Result<IpAddr> {
    let peer_ip = peer
        .ok_or_else(|| Error::internal("Missing peer address"))?
        .0
        .ip()
        .to_canonical();
    if app.trusted_proxy.map(|ip| ip.to_canonical()) == Some(peer_ip) {
        let mut values = headers.get_all("x-real-ip").iter();
        let ip = values
            .next()
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<IpAddr>().ok());
        if values.next().is_some() {
            return Err(Error::bad("Invalid X-Real-IP from trusted proxy"));
        }
        return ip
            .map(|ip| ip.to_canonical())
            .ok_or_else(|| Error::bad("Invalid X-Real-IP from trusted proxy"));
    }
    Ok(peer_ip)
}

fn parse_basic(headers: &HeaderMap) -> Option<(String, String)> {
    let mut values = headers.get_all(header::AUTHORIZATION).iter();
    let (scheme, encoded) = values.next()?.to_str().ok()?.split_once(' ')?;
    if values.next().is_some() || !scheme.eq_ignore_ascii_case("basic") || encoded.len() > 1500 {
        return None;
    }
    let decoded = String::from_utf8(STANDARD.decode(encoded.trim_start_matches(' ')).ok()?).ok()?;
    let (username, password) = decoded.split_once(':')?;
    Some((username.to_owned(), password.to_owned()))
}

pub fn random_secret() -> Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(Error::internal)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub async fn hash_password(password: String) -> Result<String> {
    let permit = HASH_SLOT.acquire().await.map_err(Error::internal)?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let mut salt = [0; 16];
        getrandom::fill(&mut salt).map_err(Error::internal)?;
        let salt = SaltString::encode_b64(&salt).map_err(Error::internal)?;
        Argon2::default()
            .hash_password(password.as_bytes(), &salt)
            .map(|hash| hash.to_string())
            .map_err(Error::internal)
    })
    .await
    .map_err(Error::internal)?
}

fn verify(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|hash| {
        Argon2::default()
            .verify_password(password.as_bytes(), &hash)
            .is_ok()
    })
}

pub async fn bootstrap(app: &App) -> Result<()> {
    let mut tx = app.db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(58133704195610222)")
        .execute(&mut *tx)
        .await?;
    let exists =
        sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM accounts WHERE username = $1)")
            .bind(ADMIN)
            .fetch_one(&mut *tx)
            .await?;
    if exists {
        return Ok(());
    }
    let password = random_secret()?;
    let hash = hash_password(password.clone()).await?;
    insert_account(&mut tx, ADMIN, "Administrator", &hash, true).await?;
    tx.commit().await?;
    eprintln!("Shinchoku first-run credentials: username {ADMIN}, temporary password {password}");
    Ok(())
}

pub async fn authenticate(
    app: &App,
    address: IpAddr,
    username: &str,
    password: String,
) -> Result<Identity> {
    let permit = HASH_SLOT.acquire().await.map_err(Error::internal)?;
    let mut tx = app.db.begin().await?;
    let address = address.to_string();
    sqlx::query("SELECT pg_advisory_xact_lock(1040, hashtext($1))")
        .bind(&address)
        .execute(&mut *tx)
        .await?;
    let retry = sqlx::query_scalar::<_, i64>(
        "SELECT ceil(extract(epoch FROM min(attempted) + interval '5 hours' - statement_timestamp()))::bigint
         FROM login_limits, unnest(attempts) AS attempted
         WHERE address = $1::inet AND attempted > statement_timestamp() - interval '5 hours'
         HAVING count(*) >= $2"
    ).bind(&address).bind(FAILURE_LIMIT).fetch_optional(&mut *tx).await?;
    if let Some(seconds) = retry {
        return Err(Error::limited(seconds.max(1) as u64));
    }
    let account = if valid_username(username) && password.len() <= 1024 {
        sqlx::query_as::<_, Account>("SELECT * FROM accounts WHERE username = $1")
            .bind(username)
            .fetch_optional(&mut *tx)
            .await?
    } else {
        None
    };
    let hash = account.as_ref().map_or_else(
        || app.dummy_hash.clone(),
        |a| Arc::from(a.password_hash.as_str()),
    );
    let recovery_hash = account
        .as_ref()
        .filter(|a| {
            a.profile.client_salt.is_none() && a.profile.is_admin && a.profile.username == ADMIN
        })
        .and_then(|_| app.recovery_hash.clone());
    let credential_matches_mode = account
        .as_ref()
        .is_some_and(|a| a.profile.client_salt.is_none() || is_client_credential(&password));
    let (valid, recovery) = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let valid = verify(&password, &hash) && credential_matches_mode;
        let recovery = !valid && recovery_hash.is_some_and(|hash| verify(&password, &hash));
        (valid, recovery)
    })
    .await
    .map_err(Error::internal)?;
    if let Some(account) = account.filter(|_| valid || recovery) {
        tx.commit().await?;
        return Ok(Identity {
            user: account.profile,
            recovery,
        });
    }
    sqlx::query(
        "INSERT INTO login_limits (address, attempts, expires_at)
         VALUES ($1::inet, ARRAY[statement_timestamp()], statement_timestamp() + interval '5 hours')
         ON CONFLICT (address) DO UPDATE SET
           attempts = ARRAY(SELECT attempted FROM unnest(login_limits.attempts) AS attempted
                            WHERE attempted > statement_timestamp() - interval '5 hours') || excluded.attempts,
           expires_at = excluded.expires_at"
    ).bind(address).execute(&mut *tx).await?;
    tx.commit().await?;
    Err(Error::unauthorized())
}

pub(crate) fn is_client_credential(value: &str) -> bool {
    value.strip_prefix("sk1.").is_some_and(|hex| {
        hex.len() == 64
            && hex
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    })
}

pub fn validate_password(password: &str) -> Result<()> {
    if is_client_credential(password) {
        return Err(Error::bad(
            "Choose a password without the reserved sign-in format",
        ));
    }
    if !(12..=1024).contains(&password.len()) || password.chars().any(char::is_control) {
        return Err(Error::bad(
            "Use a password of 12 to 1024 bytes with no control characters",
        ));
    }
    Ok(())
}

pub fn validate_name(name: &str) -> Result<()> {
    if name.trim().is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
        return Err(Error::bad("Display name must be 1 to 80 characters"));
    }
    Ok(())
}

async fn insert_account(
    conn: &mut PgConnection,
    username: &str,
    name: &str,
    hash: &str,
    admin: bool,
) -> Result<Profile> {
    let account = sqlx::query_as::<_, Profile>(
        "INSERT INTO accounts (id, username, display_name, password_hash, is_admin)
         VALUES ($1,$2,$3,$4,$5) ON CONFLICT (username) DO NOTHING RETURNING *",
    )
    .bind(Uuid::new_v4())
    .bind(username)
    .bind(name)
    .bind(hash)
    .bind(admin)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or_else(|| Error::conflict("That username already exists"))?;
    learning::seed_metrics(conn, account.id).await?;
    Ok(account)
}

fn valid_username(username: &str) -> bool {
    (3..=40).contains(&username.len())
        && username
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'-'))
}

pub async fn create_account(
    app: &App,
    username: &str,
    name: &str,
    password: String,
) -> Result<Profile> {
    if !valid_username(username) {
        return Err(Error::bad(
            "Username must be 3 to 40 lowercase letters, digits, underscores or hyphens",
        ));
    }
    validate_name(name)?;
    validate_password(&password)?;
    let hash = hash_password(password).await?;
    let mut tx = app.db.begin().await?;
    let account = insert_account(&mut tx, username, name.trim(), &hash, false).await?;
    tx.commit().await?;
    Ok(account)
}

pub async fn change_password(
    app: &App,
    identity: &Identity,
    address: IpAddr,
    current: String,
    password: String,
) -> Result<()> {
    if identity.user.client_salt.is_some() {
        return Err(Error::conflict(
            "Change your encryption password in Settings → Data",
        ));
    }
    validate_password(&password)?;
    if current.len() > 1024 {
        return Err(Error::bad("Current password must be at most 1024 bytes"));
    }
    if current == password {
        return Err(Error::bad(
            "Choose a new password different from your current password",
        ));
    }
    let verified = authenticate(app, address, &identity.user.username, current).await?;
    if verified.user.credential_version != identity.user.credential_version {
        return Err(Error::unauthorized());
    }
    let hash = hash_password(password).await?;
    let mut tx = app.db.begin().await?;
    let result = sqlx::query(
        "UPDATE accounts SET password_hash = $1, must_change_password = false, credential_version = credential_version + 1
         WHERE id = $2 AND credential_version = $3"
    ).bind(hash).bind(identity.user.id).bind(identity.user.credential_version).execute(&mut *tx).await?;
    if result.rows_affected() == 0 {
        return Err(Error::unauthorized());
    }
    sqlx::query("DELETE FROM sessions WHERE user_id = $1")
        .bind(identity.user.id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn profile(app: &App, id: Uuid) -> Result<Profile> {
    sqlx::query_as("SELECT * FROM accounts WHERE id = $1")
        .bind(id)
        .fetch_optional(&app.db)
        .await?
        .ok_or_else(Error::missing)
}

pub async fn profiles(app: &App, max: i64, offset: i64) -> Result<Vec<Profile>> {
    Ok(
        sqlx::query_as("SELECT * FROM accounts ORDER BY username LIMIT $1 OFFSET $2")
            .bind(max)
            .bind(offset)
            .fetch_all(&app.db)
            .await?,
    )
}

pub async fn delete_account(app: &App, id: Uuid) -> Result<()> {
    let change = sqlx::query("DELETE FROM accounts WHERE id = $1 AND NOT is_admin")
        .bind(id)
        .execute(&app.db)
        .await?;
    if change.rows_affected() == 0 {
        let account = profile(app, id).await?;
        if account.is_admin {
            return Err(Error::forbidden(
                "The administrator account cannot be deleted",
            ));
        }
    }
    Ok(())
}

/// Verify the current account credential and apply the selected deletion atomically.
pub async fn delete_own_data(
    app: &App,
    identity: &Identity,
    address: IpAddr,
    password: String,
    account: bool,
) -> Result<()> {
    identity.active()?;
    if account && identity.user.is_admin {
        return Err(Error::forbidden(
            "The administrator account cannot be deleted",
        ));
    }
    let verified = authenticate(app, address, &identity.user.username, password).await?;
    verified.active()?;
    if verified.user.id != identity.user.id
        || verified.user.credential_version != identity.user.credential_version
    {
        return Err(Error::unauthorized());
    }
    let user = identity.user.id;
    let mut tx = app.db.begin().await?;
    let version = sqlx::query_scalar::<_, i64>(
        "SELECT credential_version FROM accounts WHERE id = $1 FOR UPDATE",
    )
    .bind(user)
    .fetch_optional(&mut *tx)
    .await?;
    if version != Some(identity.user.credential_version) {
        return Err(Error::unauthorized());
    }
    if account {
        sqlx::query("DELETE FROM accounts WHERE id = $1 AND NOT is_admin")
            .bind(user)
            .execute(&mut *tx)
            .await?;
    } else {
        for query in [
            "DELETE FROM events WHERE user_id = $1",
            "DELETE FROM anki_kanji_maturity WHERE user_id = $1",
            "DELETE FROM metric_schedules WHERE user_id = $1",
            "DELETE FROM telemetry_events WHERE user_id = $1",
            "DELETE FROM private_logs WHERE user_id = $1",
            "DELETE FROM metrics WHERE user_id = $1 AND kind = 'custom'",
            "DELETE FROM removed_custom_metrics WHERE user_id = $1",
            "UPDATE accounts SET learning_data_revision = learning_data_revision + 1 WHERE id = $1",
        ] {
            sqlx::query(query).bind(user).execute(&mut *tx).await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

fn cookie_name(app: &App) -> &'static str {
    if app.secure_cookie {
        "__Host-shinchoku"
    } else {
        "shinchoku"
    }
}

pub fn session_token(app: &App, headers: &HeaderMap) -> Option<Vec<u8>> {
    let token = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|line| line.to_str().ok())
        .flat_map(|line| line.split(';'))
        .filter_map(|cookie| cookie.trim().split_once('='))
        .find(|(name, _)| *name == cookie_name(app))?
        .1;
    if token.len() != 43 {
        return None;
    }
    Some(Sha256::digest(token.as_bytes()).to_vec())
}

fn cookie(app: &App, value: &str, age: u64) -> String {
    let secure = if app.secure_cookie { "; Secure" } else { "" };
    format!(
        "{}={value}; Max-Age={age}; Path=/; HttpOnly; SameSite=Strict{secure}",
        cookie_name(app)
    )
}

pub fn expired_cookie(app: &App) -> String {
    cookie(app, "", 0)
}

pub async fn create_session(app: &App, identity: &Identity) -> Result<String> {
    let token = random_secret()?;
    let hash = Sha256::digest(token.as_bytes()).to_vec();
    let result = sqlx::query(
        "INSERT INTO sessions (token_hash, user_id, credential_version, recovery, expires_at)
         SELECT $1, id, credential_version, $2, now() + ($3::integer * interval '1 second')
         FROM accounts WHERE id = $4 AND credential_version = $5",
    )
    .bind(hash)
    .bind(identity.recovery)
    .bind(SESSION_SECONDS as i32)
    .bind(identity.user.id)
    .bind(identity.user.credential_version)
    .execute(&app.db)
    .await?;
    if result.rows_affected() == 0 {
        return Err(Error::unauthorized());
    }
    Ok(cookie(app, &token, SESSION_SECONDS))
}

pub async fn end_session(app: &App, headers: &HeaderMap) -> Result<()> {
    if let Some(hash) = session_token(app, headers) {
        sqlx::query("DELETE FROM sessions WHERE token_hash = $1")
            .bind(hash)
            .execute(&app.db)
            .await?;
    }
    Ok(())
}

pub async fn cleanup(app: &App) -> Result<()> {
    sqlx::query("DELETE FROM sessions WHERE expires_at <= now()")
        .execute(&app.db)
        .await?;
    sqlx::query("DELETE FROM login_limits WHERE expires_at <= now()")
        .execute(&app.db)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_preserves_colons_and_accepts_case_insensitive_scheme() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            format!("bAsIc {}", STANDARD.encode("alice:hello:world"))
                .parse()
                .unwrap(),
        );
        assert_eq!(
            parse_basic(&headers),
            Some(("alice".into(), "hello:world".into()))
        );
        headers.append(header::AUTHORIZATION, "Basic abc".parse().unwrap());
        assert_eq!(parse_basic(&headers), None);
    }

    #[tokio::test]
    async fn hashes_are_salted_and_verified() {
        let password = "a long test password".to_owned();
        let first = hash_password(password.clone()).await.unwrap();
        let second = hash_password(password.clone()).await.unwrap();
        assert_ne!(first, second);
        assert!(first.starts_with("$argon2id$"));
        assert!(verify(&password, &first));
        assert!(!verify("different password", &first));
    }
}
