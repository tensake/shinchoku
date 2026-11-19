use std::net::SocketAddr;

use axum::{
    Form,
    extract::{ConnectInfo, Multipart, OriginalUri, Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Redirect, Response},
};
use leptos::prelude::*;
use serde::Deserialize;
use uuid::Uuid;

use super::{
    UiResult,
    components::{frame, heading, icon, shell},
    entries::{self, EntryFilters},
    guard,
    manual::{self, ManualEntry},
    private_logs, with_cookie,
};
use crate::{
    App,
    api::Sharing,
    auth::{self, Identity, Profile, Web},
    backup::{self, Settings, THEMES},
    error::Error,
    learning::{self, Metric},
    progress,
};

const TABS: &[(&str, &str)] = &[
    ("profile", "Profile"),
    ("appearance", "Appearance"),
    ("sharing", "Public sharing"),
    ("password", "Password"),
    ("data", "Data"),
    ("backup", "Backup"),
];

#[derive(Deserialize)]
pub struct Notice {
    saved: Option<bool>,
    entry_added: Option<bool>,
    entry_deleted: Option<bool>,
}

pub async fn page(
    Web(identity): Web,
    OriginalUri(uri): OriginalUri,
    Query(notice): Query<Notice>,
) -> UiResult<Response> {
    let tab = uri
        .path()
        .strip_prefix("/settings/")
        .ok_or_else(Error::missing)?;
    let identity = match guard(identity, tab == "password") {
        Ok(identity) => identity,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    render_page(&identity, tab, notice.saved.unwrap_or(false), None)
}

fn render_page(
    identity: &Identity,
    tab: &str,
    saved: bool,
    error: Option<Error>,
) -> UiResult<Response> {
    let user = &identity.user;
    let initial = identity.active().is_err();
    let status = error.as_ref().map_or(StatusCode::OK, |error| error.status);
    let message = error.as_ref().map(|error| {
        if error.status == StatusCode::UNAUTHORIZED {
            "The current password could not be verified. Enter the password you used to sign in."
        } else {
            error.message.as_str()
        }
    });
    let html = if initial {
        let body = view! {
            <main class="login-shell"><section class="panel login-panel">
                <div class="login-brand">{icon("shield")}"Account setup"</div>
                <h1>"Change your password"</h1>
                <p>"Enter the temporary password you used to sign in, then choose a new password."</p>
                {password_form(user, true, message)}
                <form method="post" action="/logout"><button class="button" type="submit">"Sign out"</button></form>
            </section></main>
        };
        frame("Change password", &user.theme, body)
    } else {
        settings_page(user, tab, saved.then_some("Settings saved."), message, None)?
    };
    let mut response = (status, html).into_response();
    if let Some(error) = error {
        error.apply_retry_header(&mut response);
    }
    Ok(response)
}

fn settings_page(
    user: &Profile,
    tab: &str,
    saved: Option<&'static str>,
    message: Option<&str>,
    data_content: Option<AnyView>,
) -> UiResult<axum::response::Html<String>> {
    let title = TABS
        .iter()
        .find(|(key, _)| *key == tab)
        .map(|(_, title)| *title)
        .ok_or_else(Error::missing)?;
    let tabs = TABS.iter().map(|&(key, title)| view! {
        <a href=format!("/settings/{key}") aria-current=(key == tab).then_some("page")>{title}</a>
    }).collect_view();
    let contents = match tab {
        "profile" => profile_form(user).into_any(),
        "appearance" => appearance_form(user).into_any(),
        "sharing" => sharing_form(user).into_any(),
        "password" if user.client_salt.is_some() => view! {
            <p>"Change your account password from Log encryption."</p>
            <a class="button" href="/settings/data#log-encryption">"Open Log encryption"</a>
        }
        .into_any(),
        "password" => password_form(user, false, message).into_any(),
        "data" => data_content.ok_or_else(Error::missing)?,
        _ => backup_forms().into_any(),
    };
    let body = view! {
        {heading("Settings", "Manage your profile, preferences and data.")}
        <div class="settings-layout">
            <nav class="settings-tabs" aria-label="Settings">{tabs}</nav>
            <section class="panel padded settings-panel">
                <h2>{title}</h2>
                {saved.map(|message| view! { <p class="notice" role="status">{message}</p> })}
                {contents}
            </section>
        </div>
    };
    Ok(shell(user, "settings", "Settings", body))
}

pub async fn data(
    State(app): State<App>,
    Web(identity): Web,
    Query(notice): Query<Notice>,
    Query(filters): Query<EntryFilters>,
) -> UiResult<Response> {
    let identity = match guard(identity, false) {
        Ok(identity) => identity,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    let user = identity.user;
    let saved = if notice.entry_added.unwrap_or(false) {
        Some("Learning entry added.")
    } else {
        notice.saved.unwrap_or(false).then_some("Settings saved.")
    };
    data_page(
        &app,
        &user,
        ManualEntry::new(&user),
        saved,
        None,
        filters,
        notice.entry_deleted.unwrap_or(false),
    )
    .await
}

async fn data_page(
    app: &App,
    user: &Profile,
    entry: ManualEntry,
    saved: Option<&'static str>,
    error: Option<Error>,
    filters: EntryFilters,
    deleted: bool,
) -> UiResult<Response> {
    let events = learning::search_events(
        &app.db,
        user.id,
        filters.filter()?,
        filters.pagination(),
        filters.search(),
    );
    let metrics = learning::metrics(&app.db, user.id).await?;
    let mut conn = app.db.acquire().await.map_err(Error::from)?;
    let removed = learning::removed_metrics(&mut conn, user.id).await?;
    let status = error.as_ref().map_or(StatusCode::OK, |error| error.status);
    let encrypted = user.private_logs_enabled;
    let has_encrypted = crate::private_logs::has_entries(&app.db, user.id).await?;
    let error_message = error.as_ref().map(|error| error.message.as_str());
    let form = (!encrypted).then(|| manual::form(&metrics, entry, error_message));
    let manual_encrypted = encrypted.then(|| private_logs::encrypted_entries(Some(&metrics), user));
    drop(conn);
    let events = events.await?;
    let browser = entries::browser(&metrics, filters, events, deleted);
    let content = view! {
        {private_logs::preference(user, has_encrypted)}
        {encrypted.then_some(error_message).flatten().map(|message| view! { <p role="alert">{message}</p> })}
        {form}
        {manual_encrypted}
        {browser}
        {data_form(metrics, removed)}
    }.into_any();
    let html = settings_page(user, "data", saved, None, Some(content))?;
    Ok((status, html).into_response())
}

pub async fn add_entry(
    State(app): State<App>,
    Web(identity): Web,
    Form(entry): Form<ManualEntry>,
) -> UiResult<Response> {
    let identity = match guard(identity, false) {
        Ok(identity) => identity,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    let user = identity.user;
    let result = match entry.event() {
        Ok(event) => learning::add_event(&app.db, user.id, &user.language, event)
            .await
            .map(|_| ()),
        Err(error) => Err(error),
    };
    match result {
        Ok(()) => Ok(Redirect::to("/settings/data?entry_added=true").into_response()),
        Err(error) if error.status.is_client_error() => {
            data_page(
                &app,
                &user,
                entry,
                None,
                Some(error),
                EntryFilters::default(),
                false,
            )
            .await
        }
        Err(error) => Err(error.into()),
    }
}

pub async fn delete_entry(
    State(app): State<App>,
    Web(identity): Web,
    Path(id): Path<Uuid>,
    Query(filters): Query<EntryFilters>,
) -> UiResult<Response> {
    let identity = match guard(identity, false) {
        Ok(identity) => identity,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    learning::delete_events(&app.db, identity.user.id, vec![id]).await?;
    Ok(Redirect::to(&format!(
        "{}#entries",
        filters.link("/settings/data", filters.pagination().offset, true)
    ))
    .into_response())
}

fn data_form(metrics: Vec<Metric>, removed: Vec<String>) -> impl IntoView {
    let active: Vec<_> = metrics
        .into_iter()
        .filter(|metric| metric.kind == "custom")
        .collect();
    let empty = active.is_empty();
    let active_rows = active.into_iter().map(|metric| view! {
        <li>
            <div><b>{metric.label}</b><p class="muted"><code>{metric.key.clone()}</code>" ("{metric.unit}")"</p></div>
            <details class="danger">
                <summary>"Remove"</summary>
                <p>"This permanently deletes the metric and its events. Sources cannot add the key back until you allow it."</p>
                <form action=format!("/settings/data/{}/remove", metric.key) method="post">
                    <button type="submit" class="button danger-button">"Remove metric and events"</button>
                </form>
            </details>
        </li>
    }).collect_view();
    let has_removed = !removed.is_empty();
    let removed_rows = removed
        .into_iter()
        .map(|key| {
            view! {
                <li>
                    <code>{key.clone()}</code>
                    <form action=format!("/settings/data/{key}/allow") method="post">
                        <button type="submit" class="button">"Allow logging again"</button>
                    </form>
                </li>
            }
        })
        .collect_view();
    view! {
        <p class="muted">"Sources create custom metrics when they first log an event for a new key."</p>
        <h3>"Custom metrics"</h3>
        {empty.then(|| view! { <p class="muted">"Your sources have yet to log any custom metrics."</p> })}
        <ul class="metric-settings">{active_rows}</ul>
        {has_removed.then(|| view! { <h3>"Removed metrics"</h3><ul class="metric-settings">{removed_rows}</ul> })}
    }
}

pub async fn update_metric(
    State(app): State<App>,
    Web(identity): Web,
    Path((key, action)): Path<(String, String)>,
) -> UiResult<Response> {
    let identity = match guard(identity, false) {
        Ok(identity) => identity,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    match action.as_str() {
        "remove" => learning::remove_metric(&app.db, identity.user.id, &key).await?,
        "allow" => learning::allow_metric(&app.db, identity.user.id, &key).await?,
        _ => return Err(Error::missing().into()),
    }
    Ok(Redirect::to("/settings/data?saved=true").into_response())
}

fn profile_form(user: &Profile) -> impl IntoView {
    let presets = progress::PRESETS.iter().map(|preset| view! {
        <option selected=user.progress_preset == preset.key value=preset.key>{preset.key}</option>
    }).collect_view();
    view! {
        <dl class="account-info">
            <div><dt>"Username"</dt><dd><code>{user.username.clone()}</code></dd></div>
            <div><dt>"Account ID"</dt><dd><code>{user.id.to_string()}</code></dd></div>
        </dl>
        <form class="stack form" method="post" action="/settings/profile">
            <label>"Display name"<input name="display_name" value=user.display_name.clone() maxlength="80" required /></label>
            <label>"Dashboard language"<input name="language" value=user.language.clone() maxlength="35" required />
                <small>"Use a language tag such as ja or en. Sources can send their own language tag."</small>
            </label>
            <label>"Japanese progress preset"<select name="progress_preset">{presets}</select></label>
            <button class="button primary" type="submit">"Save profile"</button>
        </form>
    }
}

fn appearance_form(user: &Profile) -> impl IntoView {
    let themes = THEMES
        .iter()
        .map(|&(key, label)| {
            view! {
                <option selected=user.theme == key value=key>{label}</option>
            }
        })
        .collect_view();
    view! {
        <form class="stack form" method="post" action="/settings/appearance">
            <label>"Theme"<select name="theme">{themes}</select></label>
            <button class="button primary" type="submit">"Save appearance"</button>
        </form>
    }
}

fn sharing_form(user: &Profile) -> impl IntoView {
    let path = format!("/share/{}", user.id);
    view! {
        <p class="muted">"Public sharing lets anyone with your link see your display name and totals for your dashboard language."</p>
        <form class="stack form" method="post" action="/settings/sharing">
            <label class="checkbox"><input type="checkbox" name="public_share" value="true" checked=user.public_share />"Enable public sharing"</label>
            {user.public_share.then(|| view! { <a href=path>"Open public profile"{icon("arrow-right")}</a> })}
            <button class="button primary" type="submit">"Save sharing"</button>
        </form>
    }
}

fn password_form(user: &Profile, initial: bool, message: Option<&str>) -> impl IntoView + use<> {
    let current_label = if initial {
        "Temporary password"
    } else {
        "Current password"
    };
    view! {
        <form class="stack form" method="post" action="/settings/password">
            <input type="hidden" name="username" autocomplete="username" value=user.username.clone() />
            {message.map(|message| view! { <p class="notice error" role="alert">{message.to_owned()}</p> })}
            <label>{current_label}<input name="current_password" type="password" autocomplete="current-password" maxlength="1024" required /></label>
            <label>"New password"<input name="password" type="password" autocomplete="new-password" minlength="12" maxlength="1024" required />
                <small>"Use at least 12 characters. Changing your password signs you out of all sessions."</small>
            </label>
            <label>"Confirm new password"<input name="confirm_password" type="password" autocomplete="new-password" minlength="12" maxlength="1024" required /></label>
            <button class="button primary" type="submit">"Change password"</button>
        </form>
    }
}

fn backup_forms() -> impl IntoView {
    view! {
        <div class="backup-actions">
            <section><h3>"Export settings"</h3><p>"Download your display name, theme, language and progress preset as JSON."</p>
                <a class="button" href="/settings/backup/settings.json">{icon("download")}"Download settings"</a></section>
            <section><h3>"Import settings"</h3><p>"Apply preferences from a Shinchoku settings JSON file."</p>
                <form class="stack form" method="post" action="/settings/backup/import" enctype="multipart/form-data">
                    <label>"Settings file"<input type="file" name="settings" accept=".json,application/json" required /></label>
                    <button class="button" type="submit">{icon("upload")}"Import settings"</button>
                </form>
            </section>
            <section><h3>"Export account data"</h3><p>"Download your profile, preferences, metric definitions, event history and session dates as a ZIP."</p>
                <a class="button" href="/settings/backup/data.zip">{icon("download")}"Download account data"</a></section>
        </div>
    }
}

#[derive(Deserialize)]
pub struct ProfileForm {
    display_name: String,
    language: String,
    progress_preset: String,
}

pub async fn profile(
    State(app): State<App>,
    Web(identity): Web,
    Form(form): Form<ProfileForm>,
) -> UiResult<Response> {
    let identity = match guard(identity, false) {
        Ok(identity) => identity,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    backup::update_preferences(
        &app,
        identity.user.id,
        Some(&form.display_name),
        None,
        Some(&form.language),
        Some(&form.progress_preset),
    )
    .await?;
    Ok(Redirect::to("/settings/profile?saved=true").into_response())
}

#[derive(Deserialize)]
pub struct Theme {
    theme: String,
}

pub async fn appearance(
    State(app): State<App>,
    Web(identity): Web,
    Form(form): Form<Theme>,
) -> UiResult<Response> {
    let identity = match guard(identity, false) {
        Ok(identity) => identity,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    backup::update_preferences(&app, identity.user.id, None, Some(&form.theme), None, None).await?;
    Ok(Redirect::to("/settings/appearance?saved=true").into_response())
}

pub async fn sharing(
    State(app): State<App>,
    Web(identity): Web,
    Form(form): Form<Sharing>,
) -> UiResult<Response> {
    let identity = match guard(identity, false) {
        Ok(identity) => identity,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    backup::set_sharing(&app, identity.user.id, form.public_share).await?;
    Ok(Redirect::to("/settings/sharing?saved=true").into_response())
}

#[derive(Deserialize)]
pub struct PasswordForm {
    current_password: String,
    password: String,
    #[serde(default)]
    confirm_password: String,
}

pub async fn password(
    State(app): State<App>,
    Web(identity): Web,
    peer: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Form(form): Form<PasswordForm>,
) -> UiResult<Response> {
    let identity = match guard(identity, true) {
        Ok(identity) => identity,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    let ip = auth::request_ip(&app, &headers, Some(&peer))?;
    let change = if form.password == form.confirm_password {
        auth::change_password(&app, &identity, ip, form.current_password, form.password).await
    } else {
        Err(Error::bad(
            "Enter the same new password in both new password fields.",
        ))
    };
    if let Err(error) = change {
        if error.status.is_client_error() {
            return render_page(&identity, "password", false, Some(error));
        }
        return Err(error.into());
    }
    with_cookie(
        Redirect::to("/login?changed=true"),
        auth::expired_cookie(&app),
    )
}

pub async fn import(
    State(app): State<App>,
    Web(identity): Web,
    mut data: Multipart,
) -> UiResult<Response> {
    let identity = match guard(identity, false) {
        Ok(identity) => identity,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    let invalid = |_| Error::bad("Supply one valid Shinchoku settings JSON file");
    let file = data
        .next_field()
        .await
        .map_err(invalid)?
        .filter(|field| field.name() == Some("settings"))
        .ok_or_else(|| Error::bad("Supply one settings file"))?;
    let bytes = file.bytes().await.map_err(invalid)?;
    if data.next_field().await.map_err(invalid)?.is_some() {
        return Err(Error::bad("Supply one settings file").into());
    }
    let settings: Settings =
        serde_json::from_slice(&bytes).map_err(|_| Error::bad("Invalid settings JSON format"))?;
    backup::update_settings(&app, identity.user.id, settings).await?;
    Ok(Redirect::to("/settings/backup?saved=true").into_response())
}

pub async fn settings_download(Web(identity): Web) -> Response {
    match guard(identity, false) {
        Ok(identity) => backup::settings_download(&identity.user),
        Err(redirect) => redirect.into_response(),
    }
}

pub async fn data_download(State(app): State<App>, Web(identity): Web) -> UiResult<Response> {
    let identity = match guard(identity, false) {
        Ok(identity) => identity,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    Ok(backup::download(&app, identity.user.id).await?)
}
