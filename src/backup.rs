use std::{
    fs::File,
    io::{Seek, Write},
};

use axum::{
    body::Body,
    http::header,
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio_util::io::ReaderStream;
use uuid::Uuid;
use zip::{ZipWriter, write::SimpleFileOptions};

use crate::{
    App,
    auth::{self, Profile},
    error::{Error, Result},
    learning::{self, Event, Metric},
    progress, telemetry,
};

pub const THEMES: &[(&str, &str)] = &[
    ("system", "System"),
    ("light", "Light"),
    ("dark", "Dark"),
    ("rose-pine", "Rose Pine"),
    ("rose-pine-main", "Rosé Pine"),
    ("rose-pine-moon", "Rosé Pine Moon"),
    ("rose-pine-dawn", "Rosé Pine Dawn"),
    ("catppuccin", "Catppuccin Mocha"),
    ("catppuccin-mocha", "Catppuccin Mocha"),
    ("catppuccin-macchiato", "Catppuccin Macchiato"),
    ("catppuccin-frappe", "Catppuccin Frappé"),
    ("catppuccin-latte", "Catppuccin Latte"),
    ("github", "GitHub Dark"),
    ("tokyo-night", "Tokyo Night"),
    ("gruvbox", "Gruvbox Dark"),
];

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub version: u8,
    pub display_name: String,
    pub theme: String,
    pub language: String,
    pub progress_preset: String,
}

impl From<&Profile> for Settings {
    fn from(user: &Profile) -> Self {
        Self {
            version: 1,
            display_name: user.display_name.clone(),
            theme: user.theme.clone(),
            language: user.language.clone(),
            progress_preset: user.progress_preset.clone(),
        }
    }
}

pub async fn update_settings(app: &App, user: Uuid, settings: Settings) -> Result<Profile> {
    if settings.version != 1 {
        return Err(Error::bad("Unsupported settings file version"));
    }
    update_preferences(
        app,
        user,
        Some(&settings.display_name),
        Some(&settings.theme),
        Some(&settings.language),
        Some(&settings.progress_preset),
    )
    .await
}

pub async fn update_preferences(
    app: &App,
    user: Uuid,
    name: Option<&str>,
    theme: Option<&str>,
    language: Option<&str>,
    preset: Option<&str>,
) -> Result<Profile> {
    if let Some(name) = name {
        auth::validate_name(name)?;
    }
    let language = language.map(learning::language).transpose()?;
    if let Some(preset) = preset {
        progress::preset(preset)?;
    }
    if theme.is_some_and(|theme| !THEMES.iter().any(|(key, _)| *key == theme)) {
        return Err(Error::bad("Unknown theme"));
    }
    Ok(sqlx::query_as(
        "UPDATE accounts SET display_name = coalesce($2, display_name), theme = coalesce($3, theme),
             language = coalesce($4, language), progress_preset = coalesce($5, progress_preset)
         WHERE id = $1 RETURNING *"
    ).bind(user).bind(name.map(str::trim)).bind(theme).bind(language).bind(preset).fetch_one(&app.db).await?)
}

pub async fn set_sharing(app: &App, user: Uuid, enabled: bool) -> Result<Profile> {
    Ok(
        sqlx::query_as("UPDATE accounts SET public_share = $2 WHERE id = $1 RETURNING *")
            .bind(user)
            .bind(enabled)
            .fetch_one(&app.db)
            .await?,
    )
}

pub fn settings_download(user: &Profile) -> Response {
    (
        [(
            header::CONTENT_DISPOSITION,
            "attachment; filename=\"shinchoku-settings.json\"",
        )],
        axum::Json(Settings::from(user)),
    )
        .into_response()
}

enum ZipItem {
    Start(&'static str),
    Data(Vec<u8>),
}

async fn send(sender: &mpsc::Sender<ZipItem>, item: ZipItem) -> Result<()> {
    sender.send(item).await.map_err(Error::internal)
}

async fn write_json(
    sender: &mpsc::Sender<ZipItem>,
    name: &'static str,
    value: &impl Serialize,
) -> Result<()> {
    send(sender, ZipItem::Start(name)).await?;
    let mut json = serde_json::to_vec_pretty(value).map_err(Error::internal)?;
    json.push(b'\n');
    send(sender, ZipItem::Data(json)).await
}

fn archive(mut receiver: mpsc::Receiver<ZipItem>) -> Result<File> {
    let mut zip = ZipWriter::new(tempfile::tempfile().map_err(Error::internal)?);
    let options = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .large_file(true)
        .unix_permissions(0o600);
    while let Some(item) = receiver.blocking_recv() {
        match item {
            ZipItem::Start(name) => zip.start_file(name, options).map_err(Error::internal)?,
            ZipItem::Data(data) => zip.write_all(&data).map_err(Error::internal)?,
        }
    }
    let mut file = zip.finish().map_err(Error::internal)?;
    file.rewind().map_err(Error::internal)?;
    Ok(file)
}

#[derive(FromRow, Serialize)]
struct SessionDates {
    created_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
}
use sqlx::FromRow;

async fn export_rows(app: &App, user: Uuid, sender: &mpsc::Sender<ZipItem>) -> Result<()> {
    let mut tx = app.db.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *tx)
        .await?;
    let profile: Profile = sqlx::query_as("SELECT * FROM accounts WHERE id = $1")
        .bind(user)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(Error::missing)?;
    let metrics: Vec<Metric> = sqlx::query_as(
        "SELECT key, label, unit, kind FROM metrics WHERE user_id = $1 ORDER BY key",
    )
    .bind(user)
    .fetch_all(&mut *tx)
    .await?;
    let sessions: Vec<SessionDates> = sqlx::query_as(
        "SELECT created_at, expires_at FROM sessions WHERE user_id = $1 ORDER BY created_at",
    )
    .bind(user)
    .fetch_all(&mut *tx)
    .await?;
    write_json(sender, "account.json", &profile).await?;
    write_json(sender, "settings.json", &Settings::from(&profile)).await?;
    let removed = learning::removed_metrics(&mut tx, user).await?;
    write_json(sender, "metrics.json", &metrics).await?;
    write_json(sender, "removed-metrics.json", &removed).await?;
    write_json(sender, "sessions.json", &sessions).await?;
    export_event_log(&mut tx, user, sender, "events.ndjson",
        "SELECT * FROM events WHERE user_id = $1 AND ($2::timestamptz IS NULL OR (occurred_at, id) < ($2, $3))
         ORDER BY occurred_at DESC, id DESC LIMIT 200",
        |event: &Event| (event.occurred_at, event.id)).await?;
    export_event_log(&mut tx, user, sender, "telemetry.ndjson",
        "SELECT * FROM telemetry_events WHERE user_id = $1 AND ($2::timestamptz IS NULL OR (occurred_at, id) < ($2, $3))
         ORDER BY occurred_at DESC, id DESC LIMIT 200",
        |event: &telemetry::Event| (event.data.occurred_at, event.id)).await?;
    export_event_log(
        &mut tx,
        user,
        sender,
        "private-logs.ndjson",
        "SELECT id,external_id,nonce,ciphertext,created_at FROM private_logs
         WHERE user_id = $1 AND ($2::timestamptz IS NULL OR (created_at, id) < ($2, $3))
         ORDER BY created_at DESC, id DESC LIMIT 200",
        |record: &crate::private_logs::Record| (record.created_at, record.id),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn export_event_log<T>(
    conn: &mut sqlx::PgConnection,
    user: Uuid,
    sender: &mpsc::Sender<ZipItem>,
    filename: &'static str,
    sql: &'static str,
    key: impl Fn(&T) -> (DateTime<Utc>, Uuid),
) -> Result<()>
where
    T: for<'row> FromRow<'row, sqlx::postgres::PgRow> + Send + Unpin + Serialize,
{
    send(sender, ZipItem::Start(filename)).await?;
    let mut cursor: Option<(DateTime<Utc>, Uuid)> = None;
    loop {
        let events: Vec<T> = sqlx::query_as(sql)
            .bind(user)
            .bind(cursor.map(|(time, _)| time))
            .bind(cursor.map(|(_, id)| id))
            .fetch_all(&mut *conn)
            .await?;
        let Some(last) = events.last() else {
            break;
        };
        cursor = Some(key(last));
        let mut data = Vec::new();
        for event in events {
            serde_json::to_writer(&mut data, &event).map_err(Error::internal)?;
            data.push(b'\n');
        }
        send(sender, ZipItem::Data(data)).await?;
    }
    Ok(())
}

pub async fn download(app: &App, user: Uuid) -> Result<Response> {
    let (sender, receiver) = mpsc::channel(4);
    let writer = tokio::task::spawn_blocking(move || archive(receiver));
    let result = export_rows(app, user, &sender).await;
    drop(sender);
    result?;
    let file = writer.await.map_err(Error::internal)??;
    let length = file.metadata().map_err(Error::internal)?.len().to_string();
    let stream = ReaderStream::new(tokio::fs::File::from_std(file));
    Ok((
        [
            (header::CONTENT_TYPE, "application/zip"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"shinchoku-data.zip\"",
            ),
        ],
        [(header::CONTENT_LENGTH, length)],
        Body::from_stream(stream),
    )
        .into_response())
}
