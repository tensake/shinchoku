use axum::{
    Form, Json,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Redirect, Response},
};
use leptos::prelude::*;
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use super::{
    UiResult,
    components::{heading, shell},
    guard,
};
use crate::{
    App,
    auth::{Identity, Web},
    error::{Error, Result},
    learning::{self, Pagination},
    private_logs,
};

fn active(identity: Option<Identity>) -> Result<Identity> {
    let identity = identity.ok_or_else(Error::unauthorized)?;
    identity.active()?;
    Ok(identity)
}

pub async fn page(State(app): State<App>, Web(identity): Web) -> UiResult<Response> {
    let identity = match guard(identity, false) {
        Ok(identity) => identity,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    let user = identity.user;
    let (enabled, metrics) = tokio::try_join!(
        private_logs::enabled(&app.db, user.id),
        learning::metrics(&app.db, user.id),
    )?;
    let metric_options = metrics
        .into_iter()
        .map(|metric| {
            view! { <option value=metric.key>{metric.label}</option> }
        })
        .collect_view();
    let body = view! {
        {heading("Private logs", "Encrypt new records on your device before uploading them. Keep the encryption key somewhere safe.")}
        <section class="panel padded">
            <h2>"Privacy mode"</h2>
            <p>"Changing the checkbox affects new records. Existing records stay in their original format. Encrypted activity is available here and in your encrypted export."</p>
            <p class="muted">"Private records stay out of the dashboard, forecasts and leaderboard. Miiru and the Anki add-on need the same key to upload private records."</p>
            <form method="post" action="/private-logs">
                <label class="checkbox"><input type="checkbox" name="enabled" value="true" checked=enabled />"Encrypt new logs"</label>
                <button type="submit" class="button">"Save preference"</button>
            </form>
        </section>
        <div id="private-log-app">
            <section class="panel padded">
                <h2>"Unlock your records"</h2>
                <p class="muted">"Use the same key on each device. The server cannot recover it. Generate a key when setting up your first device."</p>
                <label>"64-character encryption key"<input id="private-key" type="password" autocomplete="off" spellcheck="false" maxlength="64" /></label>
                <div class="pagination">
                    <button type="button" id="private-generate" class="button">"Generate and show key"</button>
                    <button type="button" id="private-unlock" class="button">"Unlock"</button>
                </div>
                <output id="private-generated" hidden></output>
                <p id="private-status" role="status"></p>
            </section>
            {enabled.then(|| view! {
                <section class="panel padded">
                    <h2>"Add encrypted metric entry"</h2>
                    <form id="private-add">
                        <label>"Metric"<select id="private-metric">{metric_options}</select></label>
                        <label>"Amount"<input id="private-amount" type="number" min="0" step="any" required /></label>
                        <label>"Note"<input id="private-note" type="text" maxlength="2000" /></label>
                        <button type="submit" class="button" disabled id="private-save">"Encrypt and save"</button>
                    </form>
                </section>
            })}
            <section class="panel padded">
                <h2>"Encrypted records"</h2>
                <div id="private-records"></div>
                <nav class="pagination" aria-label="Encrypted log pages">
                    <button type="button" id="private-prev" class="button" disabled>"Previous"</button>
                    <button type="button" id="private-next" class="button" disabled>"Next"</button>
                </nav>
            </section>
        </div>
        <script src="/assets/private-logs.js"></script>
    };
    Ok(shell(&user, "private-logs", "Private logs", body).into_response())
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
    private_logs::set_enabled(&app.db, identity.user.id, form.enabled).await?;
    Ok(Redirect::to("/private-logs").into_response())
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
