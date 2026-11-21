use aikyatchi::{
    Button, ButtonType, ButtonVariant, Field, Markdown, NavItem, NavList, Notice, Section, Tone,
};
mod charts;
mod components;
mod data;
mod entries;
mod forecast;
mod immersion;
mod kanji;
mod leaderboard;
mod manual;
mod private_logs;
mod schedules;
mod settings;
mod styles;
mod telemetry;

use std::{
    future::{Future, poll_fn},
    net::SocketAddr,
};

use axum::{
    Form, Router,
    extract::{ConnectInfo, Path, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::{Next, from_fn},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use leptos::prelude::*;
use serde::Deserialize;
use uuid::Uuid;

use crate::{
    App, api,
    auth::{self, Identity, Web},
    error::Error,
    learning::{self, Filter},
};
use components::{frame, heading, icon, totals_table, wordmark};
use styles::Page;

pub fn routes() -> Router<App> {
    Router::new()
        .route("/", get(data::dashboard))
        .route("/data", get(data::overview))
        .route(
            "/entries",
            get(settings::entry_page).post(settings::add_entry),
        )
        .route("/entries/{id}/delete", post(settings::delete_entry))
        .route("/entries/schedules", post(schedules::create))
        .route("/entries/schedules/{id}", post(schedules::edit))
        .route("/entries/schedules/{id}/state", post(schedules::state))
        .route(
            "/assets/learning-tools.js",
            get(|| async {
                (
                    [(
                        header::CONTENT_TYPE,
                        "application/javascript; charset=utf-8",
                    )],
                    include_str!("../assets/learning-tools.js"),
                )
            }),
        )
        .route(
            "/private-logs",
            get(|| async { Redirect::to("/settings/data#log-encryption") }),
        )
        .route("/settings/data/encryption", post(private_logs::mode))
        .route(
            "/settings/data/encryption/credentials",
            get(private_logs::unlock).post(private_logs::configure),
        )
        .route(
            "/assets/log-credentials.js",
            get(|| async {
                (
                    [(
                        header::CONTENT_TYPE,
                        "application/javascript; charset=utf-8",
                    )],
                    include_str!("../assets/log-credentials.js"),
                )
            }),
        )
        .route(
            "/settings/data/encrypted-entries",
            get(private_logs::list).post(private_logs::add),
        )
        .route(
            "/settings/data/encrypted-entries/{id}",
            axum::routing::delete(private_logs::delete),
        )
        .route(
            "/assets/private-logs.js",
            get(|| async {
                (
                    [(
                        header::CONTENT_TYPE,
                        "application/javascript; charset=utf-8",
                    )],
                    include_str!("../assets/private-logs.js"),
                )
            }),
        )
        .route(
            "/leaderboard",
            get(leaderboard::page).post(leaderboard::update),
        )
        .route("/telemetry", get(telemetry::dashboard))
        .route("/telemetry/immersion", get(immersion::dashboard))
        .route("/telemetry/mined", get(immersion::mining))
        .route("/telemetry/{id}", get(telemetry::detail))
        .route(
            "/settings",
            get(|| async { Redirect::to("/settings/profile") }),
        )
        .route("/settings/{tab}", get(settings::page))
        .route("/settings/data", get(settings::data))
        .route("/settings/data/delete", post(settings::delete_data))
        .route("/settings/data/delete-account", post(settings::delete_self))
        .route("/settings/data/entries", post(settings::add_entry))
        .route(
            "/settings/data/entries/{id}/delete",
            post(settings::delete_entry),
        )
        .route(
            "/settings/data/{key}/{action}",
            post(settings::update_metric),
        )
        .route(
            "/settings/profile",
            get(settings::page).post(settings::profile),
        )
        .route(
            "/settings/appearance",
            get(settings::page).post(settings::appearance),
        )
        .route(
            "/settings/sharing",
            get(settings::page).post(settings::sharing),
        )
        .route(
            "/settings/password",
            get(settings::page).post(settings::password),
        )
        .route("/settings/backup/import", post(settings::import))
        .route(
            "/settings/backup/settings.json",
            get(settings::settings_download),
        )
        .route("/settings/backup/data.zip", get(settings::data_download))
        .route("/admin", get(data::admin).post(data::new_user))
        .route("/admin/{id}", get(data::admin_user))
        .route("/admin/{id}/delete", post(data::delete_user))
        .route("/share/{id}", get(shared))
        .route("/login", get(login).post(sign_in))
        .route("/logout", post(sign_out))
        .route("/docs", get(|| async { Redirect::to("/docs/usage") }))
        .route("/docs/{page}", get(docs))
        .route(
            "/assets/shinchoku-mark.woff",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "font/woff")],
                    include_bytes!("../assets/shinchoku-mark.woff").as_slice(),
                )
            }),
        )
        .route(
            "/assets/ui.js",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                    include_str!("../assets/ui.js"),
                )
            }),
        )
        .route(
            "/assets/aikyatchi.js",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                    aikyatchi::BROWSER_MODULE,
                )
            }),
        )
        .route(
            "/assets/aikyatchi.css",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
                    aikyatchi::STYLESHEET,
                )
            }),
        )
        .route(
            "/assets/style.css",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
                    include_str!("../assets/style.css"),
                )
            }),
        )
        .route(
            "/assets/favicon.svg",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "image/svg+xml")],
                    include_str!("../assets/favicon.svg"),
                )
            }),
        )
        .route(
            "/assets/icons.svg",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "image/svg+xml")],
                    include_str!("../assets/icons.svg"),
                )
            }),
        )
        .fallback(|| async { UiError::from(Error::missing()) })
        .layer(from_fn(render_scope))
}

async fn render_scope(request: Request, next: Next) -> Response {
    // Rendering creates arena-backed signals before and during HTML generation.
    // Enter the same owner on each poll so those signals are released with the response.
    let owner = Owner::new();
    if request.headers().contains_key("x-shinchoku-fragment") {
        owner.with(|| provide_context(styles::Fragment));
    }
    let mut response = std::pin::pin!(next.run(request));
    poll_fn(|context| owner.with(|| response.as_mut().poll(context))).await
}

pub struct UiError(Error);
pub type UiResult<T> = std::result::Result<T, UiError>;

impl From<Error> for UiError {
    fn from(error: Error) -> Self {
        Self(error)
    }
}

impl IntoResponse for UiError {
    fn into_response(self) -> Response {
        let error = self.0;
        let title = error.status.canonical_reason().unwrap_or("Request failed");
        let message = error.message.clone();
        let content = view! {
            <main class="login-shell"><Section class="login-panel">
                <h1>{title}</h1>
                <p>{message}</p>
                <a class="ak-button" data-variant="outline" href="/">"Return to dashboard"</a>
            </Section></main>
        };
        let mut response = (error.status, frame(title, "dark", content)).into_response();
        error.apply_retry_header(&mut response);
        response
    }
}

fn guard(
    identity: Option<Identity>,
    password_page: bool,
) -> std::result::Result<Identity, Redirect> {
    let identity = identity.ok_or_else(|| Redirect::to("/login"))?;
    if !password_page && identity.active().is_err() {
        return Err(Redirect::to("/settings/password"));
    }
    Ok(identity)
}

fn with_cookie(response: impl IntoResponse, cookie: String) -> UiResult<Response> {
    let mut response = response.into_response();
    response.headers_mut().append(
        header::SET_COOKIE,
        HeaderValue::from_str(&cookie).map_err(Error::internal)?,
    );
    Ok(response)
}

fn login_page(message: Option<String>, changed: bool) -> Page {
    let body = view! {
        <main class="login-shell">
            <Section class="login-panel">
                <div class="login-brand">{wordmark()}<span>"Shinchoku"</span></div>
                <header><h1>"Sign in"</h1><p>"Track your language learning progress."</p></header>
                {changed.then(|| view! { <Notice tone=Tone::Success announce=true>"Password updated. Sign in with your new password."</Notice> })}
                {message.map(|message| view! { <Notice tone=Tone::Danger>{message}</Notice> })}
                <form id="login-form" class="ak-stack form" action="/login" method="post">
                    <Field label="Username"><input class="ak-input" name="username" autocomplete="username" maxlength="40" required /></Field>
                    <Field label="Password"><input class="ak-input" id="login-password" type="password" autocomplete="current-password" maxlength="1024" required /></Field>
                    <Button kind=ButtonType::Submit variant=ButtonVariant::Primary>"Sign in"{icon("arrow-right")}</Button>
                </form>
                <p id="login-status" role="alert"></p>
                <noscript>"Enable JavaScript to sign in."</noscript>
                <a class="login-docs" href="/docs">"Documentation"</a>
            </Section>
        </main>
    };
    frame("Sign in", "dark", body)
}

#[derive(Deserialize)]
struct LoginQuery {
    changed: Option<bool>,
}

async fn login(
    Web(identity): Web,
    axum::extract::Query(query): axum::extract::Query<LoginQuery>,
) -> Response {
    match identity {
        Some(identity) if identity.active().is_err() => {
            Redirect::to("/settings/password").into_response()
        }
        Some(_) => Redirect::to("/").into_response(),
        None => login_page(None, query.changed.unwrap_or(false)).into_response(),
    }
}

#[derive(Deserialize)]
struct Login {
    username: String,
    password: String,
}

async fn sign_in(
    State(app): State<App>,
    peer: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Form(form): Form<Login>,
) -> UiResult<Response> {
    auth::check_origin(&app, &headers, true)?;
    let ip = auth::request_ip(&app, &headers, Some(&peer))?;
    let json = headers
        .get(header::ACCEPT)
        .is_some_and(|value| value == "application/json");
    let identity = match auth::authenticate(&app, ip, &form.username, form.password).await {
        Ok(identity) => identity,
        Err(error)
            if matches!(
                error.status,
                StatusCode::UNAUTHORIZED | StatusCode::TOO_MANY_REQUESTS
            ) =>
        {
            let mut response =
                (error.status, login_page(Some(error.message.clone()), false)).into_response();
            error.apply_retry_header(&mut response);
            return Ok(response);
        }
        Err(error) => return Err(error.into()),
    };
    auth::end_session(&app, &headers).await?;
    let cookie = auth::create_session(&app, &identity).await?;
    let path = if identity.active().is_ok() {
        "/"
    } else {
        "/settings/password"
    };
    if json {
        with_cookie(
            axum::Json(serde_json::json!({
                "next": path,
                "id": identity.user.id,
            })),
            cookie,
        )
    } else {
        with_cookie(Redirect::to(path), cookie)
    }
}

async fn sign_out(State(app): State<App>, headers: HeaderMap) -> UiResult<Response> {
    auth::check_origin(&app, &headers, true)?;
    auth::end_session(&app, &headers).await?;
    with_cookie(Redirect::to("/login"), auth::expired_cookie(&app))
}

async fn shared(State(app): State<App>, Path(id): Path<Uuid>) -> UiResult<Page> {
    let profile = api::shared_profile(&app, id).await?;
    let totals = learning::totals(
        &app.db,
        id,
        Filter {
            language: Some(profile.language.clone()),
            ..Filter::default()
        },
    )
    .await?;
    let title = format!("{}'s learning progress", profile.display_name);
    let body = view! {
        <main class="standalone">
            {heading(&title, &format!("Public totals for {}", profile.language))}
            <Section>{totals_table(totals)}</Section>
        </main>
    };
    Ok(frame(&title, &profile.theme, body))
}

const DOCS: &[(&str, &str, &str)] = &[
    ("usage", "Usage", include_str!("../docs/guide.md")),
    ("api", "REST API", include_str!("../docs/api.md")),
    (
        "telemetry",
        "Telemetry",
        include_str!("../docs/telemetry.md"),
    ),
    ("server", "Server setup", include_str!("../docs/server.md")),
];

async fn docs(Web(identity): Web, Path(page): Path<String>) -> UiResult<Page> {
    let (_, title, source) = DOCS
        .iter()
        .find(|(key, _, _)| *key == page)
        .ok_or_else(Error::missing)?;
    let navigation = DOCS
        .iter()
        .map(|&(key, label, _)| NavItem::new(key, label, format!("/docs/{key}")))
        .collect();
    let contents = view! {
        <div class="docs-layout">
            <NavList items=navigation current=page label="Documentation pages" class="docs-picker" />
            <section class="ak-section documentation"><Markdown source=*source /></section>
        </div>
    };
    Ok(
        match identity.filter(|identity| identity.active().is_ok()) {
            Some(identity) => components::shell(&identity.user, "docs", "Documentation", contents),
            None => frame(
                title,
                "dark",
                view! {
                    <main class="standalone"><p class="docs-brand"><a href="/" aria-label="Shinchoku">{wordmark()}</a></p>{contents}</main>
                },
            ),
        },
    )
}
