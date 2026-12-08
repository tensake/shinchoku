use std::{collections::BTreeMap, net::SocketAddr};

use axum::{
    Json, Router,
    extract::{
        ConnectInfo, DefaultBodyLimit, OriginalUri, Path, Query, State,
        rejection::{JsonRejection, QueryRejection},
    },
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::{
    App,
    auth::{self, Basic},
    backup::{self, Settings},
    client_credentials,
    error::{Error, Result},
    immersion,
    learning::{self, EventUpdate, Filter, NewEvent, NewMetric, Pagination, SeriesMode},
    progress, reports, sync, telemetry,
};

pub(crate) fn routes() -> Router<App> {
    Router::new()
        .route("/me", get(me))
        .route("/credentials", get(client_credentials::mode))
        .route("/credentials/unlock", get(client_credentials::unlock))
        .route("/me/password", post(password))
        .route("/me/settings", get(settings).put(update_settings))
        .route("/me/settings/export", get(settings_download))
        .route("/me/sharing", axum::routing::put(sharing))
        .route("/me/export", get(export))
        .route("/list_log", get(list))
        .route("/add_log", post(add))
        .route(
            "/anki/reconcile",
            post(reconcile_anki).layer(DefaultBodyLimit::max(8 * 1024 * 1024)),
        )
        .route("/anki/kanji-maturity", post(update_kanji_maturity))
        .route("/get_log", get(get_log))
        .route("/update_log", axum::routing::patch(update))
        .route("/delete_log", delete(delete_log).post(delete_log))
        .route("/logs", get(list).post(add))
        .route(
            "/logs/{id}",
            get(get_by_id).patch(update_by_id).delete(delete_by_id),
        )
        .route("/telemetry", get(list_telemetry).post(add_telemetry))
        .route("/telemetry/summary", get(telemetry_summary))
        .route("/telemetry/mined", get(mined_terms))
        .route(
            "/telemetry/{id}",
            get(get_telemetry).delete(delete_telemetry),
        )
        .route("/ingest", post(ingest))
        .route("/sync/{client}", get(sync_pull))
        .route(
            "/sync/{client}/{category}",
            axum::routing::put(sync_push)
                .layer(DefaultBodyLimit::max(sync::MAX_PAYLOAD_BYTES as usize)),
        )
        .route("/private-logs", get(private_list).post(private_add))
        .route("/private-logs/{id}", delete(private_delete))
        .route("/reports/recap", get(recap))
        .route("/reports/leaderboard", get(leaderboard))
        .route("/metrics", get(metrics).post(create_metric))
        .route("/metrics/totals", get(totals))
        .route("/metrics/daily", get(daily))
        .route("/metrics/history", get(history))
        .route("/progress/presets", get(presets))
        .route("/progress/japanese", get(japanese_progress))
        .route("/public/{id}", get(public_stats))
        .route("/admin/users", get(users).post(create_user))
        .route("/admin/users/{id}", delete(delete_user))
        .route("/admin/users/{id}/stats", get(user_stats))
        .fallback(|| async { Error::missing() })
}

type Input<T> = std::result::Result<Json<T>, JsonRejection>;
type Params<T> = std::result::Result<Query<T>, QueryRejection>;

fn input<T>(value: Input<T>) -> Result<T> {
    value
        .map(|Json(value)| value)
        .map_err(|error| Error::new(error.status(), error.body_text()))
}

fn params<T>(value: Params<T>) -> Result<T> {
    value
        .map(|Query(value)| value)
        .map_err(|error| Error::new(error.status(), error.body_text()))
}

async fn me(Basic(identity): Basic) -> impl IntoResponse {
    let mut profile = identity.user;
    profile.must_change_password |= identity.recovery;
    Json(profile)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PasswordChange {
    current_password: String,
    password: String,
}

async fn password(
    State(app): State<App>,
    Basic(identity): Basic,
    peer: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    data: Input<PasswordChange>,
) -> Result<StatusCode> {
    let ip = auth::request_ip(&app, &headers, Some(&peer))?;
    let data = input(data)?;
    auth::change_password(&app, &identity, ip, data.current_password, data.password).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn settings(Basic(identity): Basic) -> Result<impl IntoResponse> {
    identity.active()?;
    Ok(Json(Settings::from(&identity.user)))
}

async fn update_settings(
    State(app): State<App>,
    Basic(identity): Basic,
    data: Input<Settings>,
) -> Result<impl IntoResponse> {
    identity.active()?;
    let profile = backup::update_settings(&app, identity.user.id, input(data)?).await?;
    Ok(Json(Settings::from(&profile)))
}

async fn settings_download(Basic(identity): Basic) -> Result<Response> {
    identity.active()?;
    Ok(backup::settings_download(&identity.user))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Sharing {
    #[serde(default)]
    pub public_share: bool,
}

async fn sharing(
    State(app): State<App>,
    Basic(identity): Basic,
    data: Input<Sharing>,
) -> Result<impl IntoResponse> {
    identity.active()?;
    Ok(Json(
        backup::set_sharing(&app, identity.user.id, input(data)?.public_share).await?,
    ))
}

async fn export(State(app): State<App>, Basic(identity): Basic) -> Result<Response> {
    identity.active()?;
    backup::download(&app, identity.user.id).await
}

async fn list(
    State(app): State<App>,
    Basic(identity): Basic,
    filter: Params<Filter>,
    pagination: Params<Pagination>,
) -> Result<impl IntoResponse> {
    identity.active()?;
    Ok(Json(
        learning::list_events(
            &app.db,
            identity.user.id,
            params(filter)?,
            params(pagination)?,
        )
        .await?,
    ))
}

#[derive(Deserialize)]
struct AnkiReconciliation {
    remove: Vec<Uuid>,
    #[serde(default)]
    events: Vec<NewEvent>,
    #[serde(default)]
    encrypted: Vec<crate::private_logs::Input>,
}

async fn reconcile_anki(
    State(app): State<App>,
    Basic(identity): Basic,
    request: Input<AnkiReconciliation>,
) -> Result<impl IntoResponse> {
    identity.active()?;
    let request = input(request)?;
    if request
        .events
        .iter()
        .any(|event| event.source != "anki" || event.external_id.is_none())
        || (!request.events.is_empty() && !request.encrypted.is_empty())
    {
        return Err(Error::bad(
            "Provide Anki events with external IDs in one format",
        ));
    }
    let user = identity.user.id;
    let mut tx = app.db.begin().await?;
    sqlx::query_scalar::<_, Uuid>("SELECT id FROM accounts WHERE id = $1 FOR UPDATE")
        .bind(user)
        .fetch_one(&mut *tx)
        .await?;
    for statement in [
        "DELETE FROM events WHERE user_id = $1 AND id = ANY($2) AND source = 'anki'",
        "DELETE FROM private_logs WHERE user_id = $1 AND id = ANY($2)",
    ] {
        sqlx::query(statement)
            .bind(user)
            .bind(&request.remove)
            .execute(&mut *tx)
            .await?;
    }
    let mut ids = Vec::new();
    for event in request.events {
        let (event, _) =
            learning::add_event_in(&mut tx, user, &identity.user.language, event).await?;
        ids.push(event.id);
    }
    for event in request.encrypted {
        ids.push(crate::private_logs::add_in(&mut tx, user, event).await?);
    }
    tx.commit().await?;
    Ok(Json(json!({ "ids": ids })))
}

async fn update_kanji_maturity(
    State(app): State<App>,
    Basic(identity): Basic,
    data: Input<crate::kanji::Snapshot>,
) -> Result<StatusCode> {
    identity.active()?;
    crate::kanji::replace(&app.db, identity.user.id, input(data)?).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn add(
    State(app): State<App>,
    Basic(identity): Basic,
    data: Input<NewEvent>,
) -> Result<impl IntoResponse> {
    identity.active()?;
    let (event, created) = learning::add_event(
        &app.db,
        identity.user.id,
        &identity.user.language,
        input(data)?,
    )
    .await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(event)))
}

#[derive(Deserialize)]
struct EventId {
    id: Uuid,
}

async fn get_log(
    State(app): State<App>,
    Basic(identity): Basic,
    query: Params<EventId>,
) -> Result<impl IntoResponse> {
    get_by_id(State(app), Basic(identity), Path(params(query)?.id)).await
}

async fn get_by_id(
    State(app): State<App>,
    Basic(identity): Basic,
    Path(id): Path<Uuid>,
) -> Result<impl IntoResponse> {
    identity.active()?;
    Ok(Json(
        learning::get_event(&app.db, identity.user.id, id).await?,
    ))
}

async fn update(
    State(app): State<App>,
    Basic(identity): Basic,
    query: Params<EventId>,
    data: Input<EventUpdate>,
) -> Result<impl IntoResponse> {
    update_by_id(State(app), Basic(identity), Path(params(query)?.id), data).await
}

async fn update_by_id(
    State(app): State<App>,
    Basic(identity): Basic,
    Path(id): Path<Uuid>,
    data: Input<EventUpdate>,
) -> Result<impl IntoResponse> {
    identity.active()?;
    Ok(Json(
        learning::update_event(&app.db, identity.user.id, id, input(data)?).await?,
    ))
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum DeleteLogs {
    Single { id: Uuid },
    Batch { ids: Vec<Uuid> },
}

async fn delete_log(
    State(app): State<App>,
    Basic(identity): Basic,
    data: Input<DeleteLogs>,
) -> Result<impl IntoResponse> {
    identity.active()?;
    let ids = match input(data)? {
        DeleteLogs::Single { id } => vec![id],
        DeleteLogs::Batch { ids } => ids,
    };
    let deleted = learning::delete_events(&app.db, identity.user.id, ids).await?;
    Ok(Json(json!({ "deleted": deleted })))
}

async fn delete_by_id(
    State(app): State<App>,
    Basic(identity): Basic,
    Path(id): Path<Uuid>,
) -> Result<StatusCode> {
    identity.active()?;
    learning::delete_events(&app.db, identity.user.id, vec![id]).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn add_telemetry(
    State(app): State<App>,
    Basic(identity): Basic,
    value: Input<telemetry::Input>,
) -> Result<impl IntoResponse> {
    identity.active()?;
    let (event, created) = telemetry::add(
        &app.db,
        identity.user.id,
        &identity.user.language,
        input(value)?,
    )
    .await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(event)))
}

async fn list_telemetry(
    State(app): State<App>,
    Basic(identity): Basic,
    filter: Params<telemetry::Filter>,
    pagination: Params<Pagination>,
) -> Result<impl IntoResponse> {
    identity.active()?;
    let scope = params(filter)?.scope(false)?;
    Ok(Json(
        telemetry::list(&app.db, identity.user.id, &scope, params(pagination)?).await?,
    ))
}

#[derive(Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
enum Upload {
    Metric(learning::NewEvent),
    Telemetry(telemetry::Input),
    Private(crate::private_logs::Input),
}

async fn ingest(
    State(app): State<App>,
    Basic(identity): Basic,
    value: Input<Vec<Upload>>,
) -> Result<impl IntoResponse> {
    identity.active()?;
    let batch = input(value)?;
    if batch.is_empty() || batch.len() > 32 {
        return Err(Error::bad("Upload between 1 and 32 records per batch"));
    }
    let user = identity.user;
    let mut statuses = Vec::with_capacity(batch.len());
    for entry in batch {
        let result = match entry {
            Upload::Metric(data) => learning::add_event(&app.db, user.id, &user.language, data)
                .await
                .map(|_| ()),
            Upload::Telemetry(data) => telemetry::add(&app.db, user.id, &user.language, data)
                .await
                .map(|_| ()),
            Upload::Private(data) => crate::private_logs::add(&app.db, user.id, data)
                .await
                .map(|_| ()),
        };
        statuses.push(result.map_or_else(|err| err.status.as_u16(), |_| StatusCode::OK.as_u16()));
    }
    Ok(Json(json!({"statuses": statuses})))
}

async fn private_list(
    State(app): State<App>,
    Basic(identity): Basic,
    pagination: Params<Pagination>,
) -> Result<impl IntoResponse> {
    identity.active()?;
    Ok(Json(
        crate::private_logs::list(&app.db, identity.user.id, params(pagination)?).await?,
    ))
}

async fn private_add(
    State(app): State<App>,
    Basic(identity): Basic,
    value: Input<crate::private_logs::Input>,
) -> Result<impl IntoResponse> {
    identity.active()?;
    let id = crate::private_logs::add(&app.db, identity.user.id, input(value)?).await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id }))))
}

async fn private_delete(
    State(app): State<App>,
    Basic(identity): Basic,
    Path(id): Path<Uuid>,
) -> Result<StatusCode> {
    identity.active()?;
    crate::private_logs::delete(&app.db, identity.user.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn recap(
    State(app): State<App>,
    Basic(identity): Basic,
    query: Params<reports::Query>,
) -> Result<impl IntoResponse> {
    identity.active()?;
    Ok(Json(
        reports::recap(
            &app.db,
            identity.user.id,
            &identity.user.language,
            params(query)?.period,
        )
        .await?,
    ))
}

async fn leaderboard(
    State(app): State<App>,
    Basic(identity): Basic,
    query: Params<reports::Query>,
) -> Result<impl IntoResponse> {
    identity.active()?;
    Ok(Json(
        reports::board(
            &app.db,
            identity.user.id,
            &identity.user.language,
            params(query)?,
        )
        .await?,
    ))
}

async fn mined_terms(
    State(app): State<App>,
    Basic(identity): Basic,
    search: Params<immersion::MiningSearch>,
) -> Result<impl IntoResponse> {
    identity.active()?;
    Ok(Json(
        immersion::mining(&app.db, identity.user.id, params(search)?).await?,
    ))
}

async fn get_telemetry(
    State(app): State<App>,
    Basic(identity): Basic,
    Path(id): Path<Uuid>,
) -> Result<impl IntoResponse> {
    identity.active()?;
    Ok(Json(telemetry::get(&app.db, identity.user.id, id).await?))
}

async fn delete_telemetry(
    State(app): State<App>,
    Basic(identity): Basic,
    Path(id): Path<Uuid>,
) -> Result<StatusCode> {
    identity.active()?;
    telemetry::delete(&app.db, identity.user.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn telemetry_summary(
    State(app): State<App>,
    Basic(identity): Basic,
    filter: Params<telemetry::Filter>,
) -> Result<impl IntoResponse> {
    identity.active()?;
    let scope = params(filter)?.scope(true)?;
    Ok(Json(
        telemetry::summary(&app.db, identity.user.id, &scope).await?,
    ))
}

async fn metrics(State(app): State<App>, Basic(identity): Basic) -> Result<impl IntoResponse> {
    identity.active()?;
    Ok(Json(learning::metrics(&app.db, identity.user.id).await?))
}

async fn create_metric(
    State(app): State<App>,
    Basic(identity): Basic,
    data: Input<NewMetric>,
) -> Result<impl IntoResponse> {
    identity.active()?;
    Ok((
        StatusCode::CREATED,
        Json(learning::create_metric(&app.db, identity.user.id, input(data)?).await?),
    ))
}

async fn totals(
    State(app): State<App>,
    Basic(identity): Basic,
    query: Params<Filter>,
) -> Result<impl IntoResponse> {
    identity.active()?;
    Ok(Json(
        learning::totals(&app.db, identity.user.id, params(query)?).await?,
    ))
}

async fn daily(
    State(app): State<App>,
    Basic(identity): Basic,
    query: Params<Filter>,
) -> Result<impl IntoResponse> {
    identity.active()?;
    Ok(Json(
        learning::series(&app.db, identity.user.id, params(query)?, SeriesMode::Daily).await?,
    ))
}

async fn history(
    State(app): State<App>,
    Basic(identity): Basic,
    query: Params<Filter>,
) -> Result<impl IntoResponse> {
    identity.active()?;
    Ok(Json(
        learning::series(
            &app.db,
            identity.user.id,
            params(query)?,
            SeriesMode::Running,
        )
        .await?,
    ))
}

async fn presets(Basic(identity): Basic) -> Result<impl IntoResponse> {
    identity.active()?;
    Ok(Json(progress::PRESETS))
}

pub(crate) async fn japanese_progress(
    State(app): State<App>,
    Basic(identity): Basic,
    OriginalUri(uri): OriginalUri,
    query: Params<BTreeMap<String, String>>,
) -> Result<impl IntoResponse> {
    identity.active()?;
    let mut query = params(query)?;
    let key = query.remove("preset").unwrap_or_else(|| {
        if uri.path() == "/api/japanese-progress" && !query.is_empty() {
            "tenset".into()
        } else {
            identity.user.progress_preset
        }
    });
    let miiru_grammar = query
        .remove("miiru_grammar")
        .is_some_and(|v| matches!(v.as_str(), "1" | "true" | "yes"));
    let preset = progress::effective_preset(progress::preset(&key)?, miiru_grammar);
    let result = if query.is_empty() {
        progress::from_events(&app.db, identity.user.id, preset).await?
    } else {
        let values = query
            .into_iter()
            .map(|(key, value)| {
                let number = value
                    .parse::<Decimal>()
                    .map_err(|_| Error::bad(format!("Invalid value for {key}")))?;
                Ok((key, number))
            })
            .collect::<Result<_>>()?;
        progress::calculate(preset, values, true)?
    };
    Ok(Json(result))
}

pub(crate) async fn shared_profile(app: &App, id: Uuid) -> Result<auth::Profile> {
    let profile = auth::profile(app, id).await?;
    if !profile.public_share {
        return Err(Error::missing());
    }
    Ok(profile)
}

async fn public_stats(State(app): State<App>, Path(id): Path<Uuid>) -> Result<impl IntoResponse> {
    let profile = shared_profile(&app, id).await?;
    let totals = learning::totals(
        &app.db,
        id,
        Filter {
            language: Some(profile.language.clone()),
            ..Filter::default()
        },
    )
    .await?;
    Ok(Json(
        json!({ "id": id, "display_name": profile.display_name, "language": profile.language, "metrics": totals }),
    ))
}

async fn users(
    State(app): State<App>,
    Basic(identity): Basic,
    query: Params<Pagination>,
) -> Result<impl IntoResponse> {
    identity.admin()?;
    let (max, offset) = params(query)?.bounds()?;
    Ok(Json(auth::profiles(&app, max, offset).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NewUser {
    pub username: String,
    pub display_name: String,
    pub password: String,
}

async fn create_user(
    State(app): State<App>,
    Basic(identity): Basic,
    data: Input<NewUser>,
) -> Result<impl IntoResponse> {
    identity.admin()?;
    let user = input(data)?;
    Ok((
        StatusCode::CREATED,
        Json(auth::create_account(&app, &user.username, &user.display_name, user.password).await?),
    ))
}

async fn delete_user(
    State(app): State<App>,
    Basic(identity): Basic,
    Path(id): Path<Uuid>,
) -> Result<StatusCode> {
    identity.admin()?;
    auth::delete_account(&app, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn user_stats(
    State(app): State<App>,
    Basic(identity): Basic,
    Path(id): Path<Uuid>,
    query: Params<Filter>,
) -> Result<impl IntoResponse> {
    identity.admin()?;
    let profile = auth::profile(&app, id).await?;
    let totals = learning::totals(&app.db, id, params(query)?).await?;
    Ok(Json(json!({ "user": profile, "metrics": totals })))
}

async fn sync_pull(
    State(app): State<App>,
    Basic(identity): Basic,
    Path(client): Path<String>,
    query: Params<sync::PullQuery>,
) -> Result<impl IntoResponse> {
    identity.active()?;
    let since = params(query)?.since.max(0);
    Ok(Json(
        sync::pull(&app.db, identity.user.id, &client, since).await?,
    ))
}

async fn sync_push(
    State(app): State<App>,
    Basic(identity): Basic,
    Path((client, category)): Path<(String, String)>,
    data: Input<sync::PushRequest>,
) -> Result<impl IntoResponse> {
    identity.active()?;
    Ok(Json(
        sync::push(&app.db, identity.user.id, &client, &category, input(data)?).await?,
    ))
}
