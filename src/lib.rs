#![recursion_limit = "256"]

mod api;
mod auth;
mod backup;
mod client_credentials;
mod error;
mod immersion;
mod kanji;
mod learning;
mod private_logs;
mod progress;
mod reports;
mod schedules;
mod telemetry;
mod watch_together;
mod web;

use std::{
    net::{IpAddr, SocketAddr},
    sync::Arc,
};

use axum::{
    Router,
    extract::{ConnectInfo, Request, State},
    http::{HeaderValue, StatusCode, header},
    middleware,
    middleware::Next,
    response::{IntoResponse, Response},
};
use sqlx::PgPool;
use tokio::sync::Semaphore;

pub struct Config {
    pub public_origin: String,
    pub trusted_proxy: Option<IpAddr>,
    pub recovery_password: Option<String>,
}

#[derive(Clone)]
pub struct App {
    db: PgPool,
    watch_together: watch_together::WatchTogether,
    origin: Arc<str>,
    secure_cookie: bool,
    trusted_proxy: Option<IpAddr>,
    recovery_hash: Option<Arc<str>>,
    dummy_hash: Arc<str>,
    hash_slots: Arc<Semaphore>,
}

pub async fn initialize(
    db: PgPool,
    config: Config,
) -> Result<App, Box<dyn std::error::Error + Send + Sync>> {
    let origin: axum::http::Uri = config.public_origin.parse()?;
    if !matches!(origin.scheme_str(), Some("http" | "https"))
        || origin.authority().is_none()
        || origin
            .authority()
            .is_some_and(|authority| authority.as_str().contains('@'))
        || origin
            .path_and_query()
            .is_some_and(|path| path.as_str() != "/")
    {
        return Err("PUBLIC_ORIGIN must be an HTTP(S) origin without a path".into());
    }
    let secure_cookie = origin.scheme_str() == Some("https");
    if secure_cookie && config.trusted_proxy.is_none() {
        return Err("TRUSTED_PROXY_IP is required for an HTTPS public origin".into());
    }
    let authority = origin.authority().expect("checked above");
    let host = authority.host().to_ascii_lowercase();
    let host_ip = host.trim_matches(['[', ']']).parse::<IpAddr>();
    if !secure_cookie && host != "localhost" && !host_ip.is_ok_and(|ip| ip.is_loopback()) {
        return Err("An HTTP public origin must use localhost or a loopback address".into());
    }
    let default_port = if secure_cookie { 443 } else { 80 };
    let origin = match authority.port_u16() {
        Some(port) if port != default_port => {
            format!("{}://{}:{port}", origin.scheme_str().unwrap(), host)
        }
        _ => format!("{}://{}", origin.scheme_str().unwrap(), host),
    };
    if config
        .recovery_password
        .as_ref()
        .is_some_and(|p| auth::validate_password(p).is_err())
    {
        return Err("UNSECURE_ADMIN_RECOVERY_PASSWORD must be 12 to 1024 bytes".into());
    }
    sqlx::migrate!().run(&db).await?;
    let dummy_hash = auth::hash_password(auth::random_secret()?).await?;
    let recovery_hash = match config.recovery_password {
        Some(password) => {
            tracing::warn!(
                "Administrator recovery is enabled. Remove the environment variable after use."
            );
            Some(auth::hash_password(password).await?.into())
        }
        None => None,
    };
    let app = App {
        db,
        watch_together: watch_together::WatchTogether::new()?,
        origin: origin.into(),
        secure_cookie,
        trusted_proxy: config.trusted_proxy,
        recovery_hash,
        dummy_hash: dummy_hash.into(),
        hash_slots: Arc::new(Semaphore::new(4)),
    };
    auth::bootstrap(&app).await?;
    Ok(app)
}

pub fn router(app: App) -> Router {
    let watch_together = watch_together::routes(&app);
    Router::new()
        .nest(
            "/api/v1",
            api::routes().nest("/atsumaru", watch_together.clone()),
        )
        .nest("/atsumaru/api", watch_together)
        .route(
            "/api/japanese-progress",
            axum::routing::get(api::japanese_progress),
        )
        .merge(web::routes())
        .layer(axum::extract::DefaultBodyLimit::max(128 * 1024))
        .layer(middleware::from_fn_with_state(app.clone(), transport))
        .layer(middleware::from_fn(security_headers))
        .with_state(app)
}

pub async fn serve(listener: tokio::net::TcpListener, app: App) -> std::io::Result<()> {
    let cleanup = app.clone();
    let cleanup_task = tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(3600));
        loop {
            interval.tick().await;
            if let Err(error) = auth::cleanup(&cleanup).await {
                tracing::warn!(%error, "Could not clean up expired authentication records");
            }
        }
    });
    let scheduler = app.db.clone();
    let watch_together = app.watch_together.clone();
    let scheduler_task = tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(30));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            watch_together.prune();
            if let Err(error) = schedules::tick(&scheduler, chrono::Utc::now()).await {
                tracing::warn!(%error, "Could not check for due metric schedules");
            }
        }
    });
    let result = axum::serve(
        listener,
        router(app).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async {
        let _ = tokio::signal::ctrl_c().await;
    })
    .await;
    cleanup_task.abort();
    scheduler_task.abort();
    result
}

async fn transport(State(app): State<App>, request: Request, next: Next) -> Response {
    if app.secure_cookie {
        let peer = request
            .extensions()
            .get::<ConnectInfo<SocketAddr>>()
            .map(|peer| peer.0.ip().to_canonical());
        let mut values = request.headers().get_all("x-forwarded-proto").iter();
        if peer != app.trusted_proxy.map(|ip| ip.to_canonical())
            || !values.next().is_some_and(|value| value == "https")
            || values.next().is_some()
        {
            return error::Error::new(
                StatusCode::FORBIDDEN,
                "Connect through the configured HTTPS endpoint",
            )
            .into_response();
        }
    }
    next.run(request).await
}

const CONTENT_SECURITY_POLICY_VALUE: &str = "default-src 'none'; style-src 'self'; img-src 'self'; font-src 'self'; script-src 'self'; connect-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'";

async fn security_headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("same-origin"),
    );
    headers
        .entry(header::CONTENT_SECURITY_POLICY)
        .or_insert(HeaderValue::from_static(CONTENT_SECURITY_POLICY_VALUE));
    response
}
