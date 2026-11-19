use axum::{
    Form, Json,
    extract::ConnectInfo,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Redirect, Response},
};
use leptos::prelude::*;
use serde::Deserialize;
use serde_json::json;
use std::net::SocketAddr;
use uuid::Uuid;

use super::{UiResult, with_cookie};
use crate::{
    App,
    auth::{self, Identity, Web},
    client_credentials,
    error::{Error, Result},
    learning::{Metric, Pagination},
    private_logs,
};

fn active(identity: Option<Identity>) -> Result<Identity> {
    let identity = identity.ok_or_else(Error::unauthorized)?;
    identity.active()?;
    Ok(identity)
}

pub fn preference(user: &crate::auth::Profile, has_entries: bool) -> impl IntoView + use<> {
    let enabled = user.private_logs_enabled;
    let enrolled = user.client_salt.is_some();
    view! {
        <section class="settings-data-section" id="log-encryption" data-enrolled=enrolled.to_string()>
            <h3>"Log encryption"</h3>
            <p class="muted">"Encrypt new metric and telemetry entries on your device. Existing entries keep their original format. Reports and leaderboards use readable entries."</p>
            <form id="encryption-mode" method="post" action="/settings/data/encryption">
                <label class="checkbox"><input id="encryption-enabled" type="checkbox" name="enabled" value="true" checked=enabled />"Encrypt new logs"</label>
                <button type="submit" class="button">"Save preference"</button>
            </form>
            {enrolled.then(|| view! {
                <button type="button" id="encryption-change-password" class="button">"Change account password"</button>
            })}
            {(!enrolled && (enabled || has_entries)).then(|| view! {
                <button type="button" id="encryption-upgrade" class="button">"Set up password-based encryption"</button>
            })}
            <form id="encryption-setup" hidden>
                <p>"Choose a new account password. Use it to sign in to Shinchoku, Miiru, and Anki. Keep a copy somewhere safe so you can recover your encrypted logs."</p>
                <label>"Current password"<input id="encryption-current" type="password" autocomplete="current-password" maxlength="1024" required /></label>
                <label>"New password"<input id="encryption-password" type="password" autocomplete="new-password" minlength="12" maxlength="1024" required /></label>
                <label>"Confirm new password"<input id="encryption-confirm" type="password" autocomplete="new-password" required /></label>
                {(!enrolled && has_entries).then(|| view! {
                    <label>"Previous encryption key"<input id="encryption-legacy" type="password" autocomplete="off" minlength="64" maxlength="64" required /></label>
                })}
                <button type="submit" class="button">"Save account password"</button>
            </form>
            <p id="encryption-status" role="status"></p>
        </section>
    }
}

pub fn encrypted_entries(
    metrics: Option<&[Metric]>,
    user: &crate::auth::Profile,
) -> impl IntoView + use<> {
    let id = user.id.to_string();
    let enrolled = user.client_salt.is_some();
    let metric_options = metrics.map(|metrics| {
        metrics
            .iter()
            .map(|metric| {
                view! { <option value=metric.key.clone()>{metric.label.clone()}</option> }
            })
            .collect_view()
    });
    view! {
        <section class="panel padded" id="private-log-app" data-account=id data-enrolled=enrolled.to_string()>
            <h3>"Encrypted entries"</h3>
            <p id="private-status" role="status"></p>
            {metric_options.map(|options| view! {
                <form id="private-add">
                    <label>"Metric"<select id="private-metric">{options}</select></label>
                    <label>"Amount"<input id="private-amount" type="number" min="0" step="any" required /></label>
                    <label>"Note"<input id="private-note" type="text" maxlength="2000" /></label>
                    <button type="submit" class="button" disabled id="private-save">"Add encrypted entry"</button>
                </form>
            })}
            <div id="private-records"></div>
            <nav class="pagination" aria-label="Encrypted entry pages">
                <button type="button" id="private-prev" class="button" disabled>"Previous"</button>
                <button type="button" id="private-next" class="button" disabled>"Next"</button>
            </nav>
        </section>
        <script defer src="/assets/private-logs.js"></script>
    }
}

#[derive(Deserialize)]
pub struct Mode {
    #[serde(default)]
    enabled: bool,
}

pub async fn mode(
    State(app): State<App>,
    Web(identity): Web,
    Form(form): Form<Mode>,
) -> UiResult<Response> {
    let identity = active(identity)?;
    if form.enabled && identity.user.client_salt.is_none() {
        return Err(Error::bad("Set up password-based encryption first").into());
    }
    private_logs::set_enabled(&app.db, identity.user.id, form.enabled).await?;
    Ok(Redirect::to("/settings/data?saved=true#log-encryption").into_response())
}

pub async fn unlock(
    State(app): State<App>,
    Web(identity): Web,
) -> Result<Json<client_credentials::WrappedKey>> {
    let identity = active(identity)?;
    Ok(Json(
        client_credentials::wrapped_key(&app, identity.user.id).await?,
    ))
}

pub async fn configure(
    State(app): State<App>,
    Web(identity): Web,
    peer: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(input): Json<client_credentials::Configure>,
) -> UiResult<Response> {
    let identity = active(identity)?;
    let current = input
        .current_credential
        .clone()
        .ok_or_else(Error::unauthorized)?;
    let ip = auth::request_ip(&app, &headers, Some(&peer))?;
    let verified = auth::authenticate(&app, ip, &identity.user.username, current).await?;
    verified.active()?;
    if verified.user.credential_version != identity.user.credential_version {
        return Err(Error::unauthorized().into());
    }
    let updated = client_credentials::configure(&app, &identity, input).await?;
    let cookie = auth::create_session(&app, &updated).await?;
    with_cookie(Json(json!({ "id": updated.user.id })), cookie)
}

pub async fn list(
    State(app): State<App>,
    Web(identity): Web,
    Query(pagination): Query<Pagination>,
) -> Result<impl IntoResponse> {
    let identity = active(identity)?;
    Ok(Json(
        private_logs::list(&app.db, identity.user.id, pagination).await?,
    ))
}

pub async fn add(
    State(app): State<App>,
    Web(identity): Web,
    Json(value): Json<private_logs::Input>,
) -> Result<impl IntoResponse> {
    let identity = active(identity)?;
    let id = private_logs::add(&app.db, identity.user.id, value).await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id }))))
}

pub async fn delete(
    State(app): State<App>,
    Web(identity): Web,
    Path(id): Path<Uuid>,
) -> Result<StatusCode> {
    let identity = active(identity)?;
    private_logs::delete(&app.db, identity.user.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}
