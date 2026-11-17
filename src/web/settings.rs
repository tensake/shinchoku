use std::net::SocketAddr;

use axum::{
    Form,
    extract::{ConnectInfo, Multipart, OriginalUri, Query, State},
    http::HeaderMap,
    response::{IntoResponse, Redirect, Response},
};
use leptos::prelude::*;
use serde::Deserialize;

use super::{
    UiResult,
    components::{frame, heading, icon, shell},
    guard, with_cookie,
};
use crate::{
    App,
    api::{PasswordChange, Sharing},
    auth::{self, Profile, Web},
    backup::{self, Settings, THEMES},
    error::Error,
    progress,
};

const TABS: &[(&str, &str)] = &[
    ("profile", "Profile"),
    ("appearance", "Appearance"),
    ("sharing", "Public sharing"),
    ("password", "Password"),
    ("backup", "Backup"),
];

#[derive(Deserialize)]
pub struct Notice {
    saved: Option<bool>,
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
    if identity.active().is_err() {
        let body = view! {
            <main class="login-shell"><section class="panel login-panel">
                <div class="login-brand">{icon("shield")}"Account setup"</div>
                <h1>"Change your password"</h1>
                <p>"Choose a password only you know before using Shinchoku."</p>
                {password_form()}
                <form method="post" action="/logout"><button class="button" type="submit">"Sign out"</button></form>
            </section></main>
        };
        return Ok(frame("Change password", &identity.user.theme, body).into_response());
    }
    let user = identity.user;
    let title = TABS
        .iter()
        .find(|(key, _)| *key == tab)
        .map(|(_, title)| *title)
        .ok_or_else(Error::missing)?;
    let tabs = TABS.iter().map(|&(key, title)| view! {
        <a href=format!("/settings/{key}") aria-current=(key == tab).then_some("page")>{title}</a>
    }).collect_view();
    let contents = match tab {
        "profile" => profile_form(&user).into_any(),
        "appearance" => appearance_form(&user).into_any(),
        "sharing" => sharing_form(&user).into_any(),
        "password" => password_form().into_any(),
        _ => backup_forms().into_any(),
    };
    let body = view! {
        {heading("Settings", "Manage your profile, preferences and data.")}
        <div class="settings-layout">
            <nav class="settings-tabs" aria-label="Settings">{tabs}</nav>
            <section class="panel padded settings-panel">
                <h2>{title}</h2>
                {notice.saved.unwrap_or(false).then(|| view! { <p class="notice" role="status">"Settings saved."</p> })}
                {contents}
            </section>
        </div>
    };
    Ok(shell(&user, "settings", "Settings", body).into_response())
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

fn password_form() -> impl IntoView {
    view! {
        <form class="stack form" method="post" action="/settings/password">
            <label>"Current password"<input name="current_password" type="password" autocomplete="current-password" maxlength="1024" required /></label>
            <label>"New password"<input name="password" type="password" autocomplete="new-password" minlength="12" maxlength="1024" required />
                <small>"Use at least 12 characters. Changing your password signs you out of all sessions."</small>
            </label>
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

pub async fn password(
    State(app): State<App>,
    Web(identity): Web,
    peer: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Form(form): Form<PasswordChange>,
) -> UiResult<Response> {
    let identity = match guard(identity, true) {
        Ok(identity) => identity,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    let ip = auth::request_ip(&app, &headers, Some(&peer))?;
    auth::change_password(&app, &identity, ip, form.current_password, form.password).await?;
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
