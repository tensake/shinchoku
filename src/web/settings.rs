use std::net::SocketAddr;

use aikyatchi::{
    Button, ButtonSize, ButtonType, ButtonVariant, Checkbox, Divider, Field, Link, NavItem,
    NavList, Notice, PickerItem, Section, SegmentedPicker, ThemeId, ThemeSelector, Tone,
};
use axum::{
    Form, Json,
    extract::{ConnectInfo, Multipart, OriginalUri, Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Redirect, Response},
};
use leptos::prelude::*;
use serde::Deserialize;
use uuid::Uuid;

use super::{
    UiResult,
    components::{frame, heading, icon, link_button, shell},
    entries::{self, EntryFilters},
    guard,
    manual::{self, ManualEntry},
    private_logs, with_cookie,
};
use crate::{
    App,
    api::Sharing,
    auth::{self, Identity, Profile, Web},
    backup::{self, Settings},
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
pub struct NoticeQuery {
    saved: Option<bool>,
    entry_added: Option<bool>,
    entry_deleted: Option<bool>,
    data_deleted: Option<bool>,
}

pub async fn page(
    Web(identity): Web,
    OriginalUri(uri): OriginalUri,
    Query(notice): Query<NoticeQuery>,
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
                .to_owned()
        } else {
            error.message.clone()
        }
    });
    let html = if initial {
        let form = password_form(user, true, message);
        let body = view! {
            <main class="login-shell">
                <Section class="login-panel">
                    <div class="login-brand">{icon("shield")}<span>"Account setup"</span></div>
                    <h1>"Change your password"</h1>
                    <p>"Enter the temporary password you used to sign in, then choose a new password."</p>
                    {form}
                    <form method="post" action="/logout">
                        <Button variant=ButtonVariant::Secondary kind=ButtonType::Submit>"Sign out"</Button>
                    </form>
                </Section>
            </main>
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
    message: Option<String>,
    data_content: Option<AnyView>,
) -> UiResult<axum::response::Html<String>> {
    let title = TABS
        .iter()
        .find(|(key, _)| *key == tab)
        .map(|(_, title)| *title)
        .ok_or_else(Error::missing)?;
    let nav_items: Vec<NavItem> = TABS
        .iter()
        .map(|&(key, label)| NavItem::new(key, label, format!("/settings/{key}")))
        .collect();
    let contents = match tab {
        "profile" => profile_form(user).into_any(),
        "appearance" => appearance_form(user).into_any(),
        "sharing" => sharing_form(user).into_any(),
        "password" if user.client_salt.is_some() => view! {
            <div class="ak-stack">
                <p>"Change your account password from Log encryption."</p>
                <div>{link_button("/settings/data#log-encryption", ButtonVariant::Secondary, ButtonSize::Medium, "Open Log encryption")}</div>
            </div>
        }
        .into_any(),
        "password" => password_form(user, false, message).into_any(),
        "data" => data_content.ok_or_else(Error::missing)?,
        _ => backup_forms().into_any(),
    };
    let body = view! {
        {heading("Settings", "Manage your profile, preferences and data.")}
        <div class="settings-layout">
            <NavList class="settings-tabs" label="Settings" items=nav_items current=tab.to_owned() />
            <Section class="settings-panel" title=title>
                <div class="ak-stack">
                    {saved.map(|message| view! { <Notice tone=Tone::Success announce=true>{message}</Notice> })}
                    {contents}
                </div>
            </Section>
        </div>
    };
    Ok(shell(user, "settings", "Settings", body))
}

pub async fn data(
    State(app): State<App>,
    Web(identity): Web,
    Query(notice): Query<NoticeQuery>,
) -> UiResult<Response> {
    let identity = match guard(identity, false) {
        Ok(identity) => identity,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    let user = &identity.user;
    let metrics = learning::metrics(&app.db, user.id).await?;
    let removed =
        learning::removed_metrics(&mut *app.db.acquire().await.map_err(Error::from)?, user.id)
            .await?;
    let has_encrypted = crate::private_logs::has_entries(&app.db, user.id).await?;
    let content = view! {
        <div class="ak-stack">
            <p class="muted">"Add and browse learning records in "<Link href="/entries">"Entries"</Link>"."</p>
            <Divider />
            {private_logs::preference(user, has_encrypted)}
            <Divider />
            {data_form(metrics, removed)}
            <Divider />
            {account_data(user)}
        </div>
    }
    .into_any();
    let saved = if notice.data_deleted.unwrap_or(false) {
        Some("Learning and telemetry data deleted.")
    } else {
        notice.saved.unwrap_or(false).then_some("Settings saved.")
    };
    Ok(settings_page(user, "data", saved, None, Some(content))?.into_response())
}

pub async fn entry_page(
    State(app): State<App>,
    Web(identity): Web,
    Query(notice): Query<NoticeQuery>,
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
    render_entries(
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

async fn render_entries(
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
    let status = error.as_ref().map_or(StatusCode::OK, |error| error.status);
    let encrypted = user.private_logs_enabled;
    let has_encrypted = crate::private_logs::has_entries(&app.db, user.id).await?;
    let error_message = error.as_ref().map(|error| error.message.clone());
    let form = (!encrypted).then(|| manual::form(&metrics, entry, error_message.clone()));
    let manual_encrypted = (encrypted || has_encrypted)
        .then(|| private_logs::encrypted_entries(encrypted.then_some(metrics.as_slice()), user));
    let events = events.await?;
    let browser = entries::browser(&metrics, filters, events, deleted);
    let content = view! {
        {heading("Entries", "")}
        {saved.map(|message| view! { <Notice tone=Tone::Success announce=true>{message}</Notice> })}
        {encrypted.then_some(error_message).flatten().map(|message| view! { <Notice tone=Tone::Danger announce=true>{message}</Notice> })}
        {form}
        {manual_encrypted}
        {browser}
    };
    Ok((status, shell(user, "entries", "Entries", content)).into_response())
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
        Ok(()) => Ok(Redirect::to("/entries?entry_added=true").into_response()),
        Err(error) if error.status.is_client_error() => {
            render_entries(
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
        filters.link("/entries", filters.pagination().offset, true)
    ))
    .into_response())
}

fn account_data(user: &Profile) -> impl IntoView + use<> {
    view! {
        <section class="settings-data-section ak-stack">
            <div>
                <h3>"Export account data"</h3>
                <p class="muted">"Download your profile, preferences, learning and telemetry records as a ZIP."</p>
            </div>
            <div>
                {link_button("/settings/backup/data.zip", ButtonVariant::Secondary, ButtonSize::Medium, view! {
                    <span class="ak-button-icon" aria-hidden="true">{icon("download")}</span>
                    <span>"Download account data"</span>
                })}
            </div>
        </section>
        <Divider />
        <section class="account-danger ak-stack">
            <h3>"Delete data or account"</h3>
            {deletion_control(user, false)}
            {if user.is_admin {
                view! { <p class="muted">"The server administrator account is required to manage this instance."</p> }.into_any()
            } else {
                deletion_control(user, true).into_any()
            }}
        </section>
    }
}

fn deletion_control(user: &Profile, account: bool) -> impl IntoView + use<> {
    let (id, title, description, action) = if account {
        (
            "confirm-account-deletion",
            "Delete account",
            "Permanently delete your account and all associated records. Your current session will end.",
            "/settings/data/delete-account",
        )
    } else {
        (
            "confirm-data-deletion",
            "Delete all data",
            "Permanently delete your learning entries, telemetry, encrypted logs, and custom metrics. Your account and preferences are kept.",
            "/settings/data/delete",
        )
    };
    let heading = format!("{id}-title");
    let salt = user.client_salt.clone();
    let plain_fallback = salt.is_none();
    let confirmation = move |modal: bool| {
        view! {
            <form class="ak-stack" method="post" action=action data-password-confirmation=""
                data-client-salt=salt.clone()>
                <p class="muted">{description}</p>
                <Field label="Current password">
                    <input class="ak-input" name="password" type="password" autocomplete="current-password" maxlength="1024" required />
                </Field>
                <p class="ak-notice deletion-status" data-tone="danger" role="alert"></p>
                <div class="confirmation-actions">
                    {modal.then(|| view! {
                        <button class="ak-button" data-variant="secondary" type="button" data-close-dialog="" autofocus>"Cancel"</button>
                    })}
                    <Button variant=ButtonVariant::Danger kind=ButtonType::Submit>{title}</Button>
                </div>
            </form>
        }
    };
    view! {
        <div>
            <button type="button" class="ak-button" data-variant="danger" data-open-dialog=id hidden>
                <span class="ak-button-icon" aria-hidden="true">{icon("trash")}</span>
                <span>{title}</span>
            </button>
            <dialog id=id class="confirmation-dialog" aria-labelledby=heading>
                <h3 id=heading.clone()>{title}</h3>
                {confirmation(true)}
            </dialog>
            {plain_fallback.then(|| view! {
                <noscript><details class="danger"><summary>{title}</summary>{confirmation(false)}</details></noscript>
            })}
        </div>
    }
}

#[derive(Deserialize)]
pub struct DeleteConfirmation {
    password: String,
}

pub async fn delete_data(
    State(app): State<App>,
    Web(identity): Web,
    peer: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Form(form): Form<DeleteConfirmation>,
) -> UiResult<Response> {
    confirm_deletion(app, identity, peer, headers, form, false).await
}

pub async fn delete_self(
    State(app): State<App>,
    Web(identity): Web,
    peer: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Form(form): Form<DeleteConfirmation>,
) -> UiResult<Response> {
    confirm_deletion(app, identity, peer, headers, form, true).await
}

async fn confirm_deletion(
    app: App,
    identity: Option<Identity>,
    peer: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    form: DeleteConfirmation,
    account: bool,
) -> UiResult<Response> {
    let identity = identity.ok_or_else(Error::unauthorized)?;
    identity.active()?;
    let ip = auth::request_ip(&app, &headers, Some(&peer))?;
    let result = auth::delete_own_data(&app, &identity, ip, form.password, account).await;
    let json = headers
        .get(axum::http::header::ACCEPT)
        .is_some_and(|value| value == "application/json");
    if json {
        if let Err(error) = result {
            let mut response = (
                error.status,
                Json(serde_json::json!({ "error": error.message })),
            )
                .into_response();
            error.apply_retry_header(&mut response);
            return Ok(response);
        }
    } else {
        result?;
    }
    let path = if account {
        "/login"
    } else {
        "/settings/data?data_deleted=true"
    };
    let response = if json {
        Json(serde_json::json!({ "redirect": path })).into_response()
    } else {
        Redirect::to(path).into_response()
    };
    if account {
        with_cookie(response, auth::expired_cookie(&app))
    } else {
        Ok(response)
    }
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
                    <Button variant=ButtonVariant::Danger size=ButtonSize::Small kind=ButtonType::Submit>"Remove metric and events"</Button>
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
                        <Button variant=ButtonVariant::Secondary size=ButtonSize::Small kind=ButtonType::Submit>"Allow logging again"</Button>
                    </form>
                </li>
            }
        })
        .collect_view();
    view! {
        <div class="ak-stack">
            <div>
                <h3>"Custom metrics"</h3>
                <p class="muted">"Sources create custom metrics when they first log an event for a new key."</p>
            </div>
            {empty.then(|| view! { <p class="muted">"Your sources have yet to log any custom metrics."</p> })}
            <ul class="metric-settings">{active_rows}</ul>
            {has_removed.then(|| view! {
                <div class="ak-stack">
                    <h3>"Removed metrics"</h3>
                    <ul class="metric-settings">{removed_rows}</ul>
                </div>
            })}
        </div>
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

fn profile_form(user: &Profile) -> impl IntoView + use<> {
    let preset_items: Vec<PickerItem> = progress::PRESETS
        .iter()
        .map(|preset| PickerItem::new(preset.key, preset.key))
        .collect();
    let username = user.username.clone();
    let account_id = user.id.to_string();
    let display_name = user.display_name.clone();
    let language = user.language.clone();
    let progress_preset = user.progress_preset.clone();
    view! {
        <div class="ak-stack">
            <dl class="account-info">
                <div><dt>"Username"</dt><dd><code>{username}</code></dd></div>
                <div><dt>"Account ID"</dt><dd><code>{account_id}</code></dd></div>
            </dl>
            <Divider />
            <form class="ak-stack form" method="post" action="/settings/profile">
                <Field label="Display name">
                    <input class="ak-input" name="display_name" value=display_name maxlength="80" required />
                </Field>
                <Field label="Dashboard language"
                    hint="Use a language tag such as ja or en. Sources can send their own language tag."
                    hint_id="language-hint">
                    <input class="ak-input" name="language" value=language maxlength="35" required aria-describedby="language-hint" />
                </Field>
                <SegmentedPicker name="progress_preset" label="Japanese progress preset" show_label=true
                    items=preset_items selected=progress_preset />
                <div>
                    <Button variant=ButtonVariant::Primary kind=ButtonType::Submit>"Save profile"</Button>
                </div>
            </form>
        </div>
    }
}

fn legacy_theme_key(theme: ThemeId) -> &'static str {
    match theme {
        ThemeId::CatppuccinMocha => "catppuccin",
        ThemeId::RosePineMain => "rose-pine",
        _ => theme.key(),
    }
}

fn appearance_form(user: &Profile) -> impl IntoView + use<> {
    let current_theme = user.theme.parse::<ThemeId>().unwrap_or_default();
    view! {
        <form class="ak-stack" method="post" action="/settings/appearance" data-auto-submit="">
            <ThemeSelector selected=current_theme name="theme"
                description="Choose an appearance for your account. System follows your device."
                themes=ThemeId::SHINCHOKU.to_vec()
                form_value=legacy_theme_key />
            <div>
                <button class="ak-button" data-variant="primary" type="submit" data-filter-submit="">"Save appearance"</button>
            </div>
        </form>
    }
}

fn sharing_form(user: &Profile) -> impl IntoView + use<> {
    let path = format!("/share/{}", user.id);
    let public_share = user.public_share;
    view! {
        <div class="ak-stack">
            <p class="muted">"Public sharing lets anyone with your link see your display name and totals for your dashboard language."</p>
            <form class="ak-stack form" method="post" action="/settings/sharing">
                <Checkbox name="public_share" value="true" label="Enable public sharing" checked=public_share />
                {public_share.then(|| view! {
                    <div><Link href=path><span>"Open public profile"</span>{icon("arrow-right")}</Link></div>
                })}
                <div>
                    <Button variant=ButtonVariant::Primary kind=ButtonType::Submit>"Save sharing"</Button>
                </div>
            </form>
        </div>
    }
}

fn password_form(user: &Profile, initial: bool, message: Option<String>) -> impl IntoView + use<> {
    let current_label = if initial {
        "Temporary password"
    } else {
        "Current password"
    };
    let username = user.username.clone();
    view! {
        <form class="ak-stack form" method="post" action="/settings/password">
            <input type="hidden" name="username" autocomplete="username" value=username />
            {message.map(|message| view! { <Notice tone=Tone::Danger announce=true>{message}</Notice> })}
            <Field label=current_label>
                <input class="ak-input" name="current_password" type="password" autocomplete="current-password" maxlength="1024" required />
            </Field>
            <Field label="New password"
                hint="Use at least 12 characters. Changing your password signs you out of all sessions."
                hint_id="password-hint">
                <input class="ak-input" name="password" type="password" autocomplete="new-password" minlength="12" maxlength="1024" required aria-describedby="password-hint" />
            </Field>
            <Field label="Confirm new password">
                <input class="ak-input" name="confirm_password" type="password" autocomplete="new-password" minlength="12" maxlength="1024" required />
            </Field>
            <div>
                <Button variant=ButtonVariant::Primary kind=ButtonType::Submit>"Change password"</Button>
            </div>
        </form>
    }
}

fn backup_forms() -> impl IntoView {
    view! {
        <div class="backup-actions ak-stack">
            <section class="ak-stack">
                <div>
                    <h3>"Export settings"</h3>
                    <p class="muted">"Download your display name, theme, language and progress preset as JSON."</p>
                </div>
                <div>
                    {link_button("/settings/backup/settings.json", ButtonVariant::Secondary, ButtonSize::Medium, view! {
                        <span class="ak-button-icon" aria-hidden="true">{icon("download")}</span>
                        <span>"Download settings"</span>
                    })}
                </div>
            </section>
            <Divider />
            <section class="ak-stack">
                <div>
                    <h3>"Import settings"</h3>
                    <p class="muted">"Apply preferences from a Shinchoku settings JSON file."</p>
                </div>
                <form class="ak-stack form" method="post" action="/settings/backup/import" enctype="multipart/form-data">
                    <Field label="Settings file">
                        <input class="ak-input" type="file" name="settings" accept=".json,application/json" required />
                    </Field>
                    <div>
                        <Button variant=ButtonVariant::Secondary kind=ButtonType::Submit icon=|| icon("upload")>"Import settings"</Button>
                    </div>
                </form>
            </section>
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
