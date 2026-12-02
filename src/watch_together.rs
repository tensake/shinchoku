use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use atsumaru::{AccountId, Embedded};
use axum::{
    Router,
    extract::{Request, State},
    middleware::{self, Next},
    response::Response,
};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use uuid::Uuid;

use crate::{
    App, auth,
    error::{Error, Result},
};

const MAX_VERIFIED_CREDENTIALS: usize = 256;
const CREDENTIAL_TTL: Duration = Duration::from_secs(300);

type CacheKey = (IpAddr, [u8; 32]);

#[derive(Clone, Copy)]
struct Verified {
    user: Uuid,
    version: i64,
    expires: Instant,
}

#[derive(Clone)]
pub(crate) struct WatchTogether {
    rooms: Embedded,
    cache_key: [u8; 32],
    verified: Arc<Mutex<HashMap<CacheKey, Verified>>>,
}

impl WatchTogether {
    pub(crate) fn new() -> Result<Self> {
        let mut cache_key = [0; 32];
        getrandom::fill(&mut cache_key).map_err(Error::internal)?;
        Ok(Self {
            rooms: Embedded::default(),
            cache_key,
            verified: Arc::default(),
        })
    }

    pub(crate) fn prune(&self) {
        self.rooms.prune();
        let now = Instant::now();
        self.verified
            .lock()
            .unwrap()
            .retain(|_, entry| entry.expires > now);
    }

    async fn authenticate(&self, app: &App, request: Request) -> Result<(Uuid, Request)> {
        let (parts, body) = request.into_parts();
        let (ip, username, password) = auth::basic_credentials(app, &parts)?;
        let mut digest = Hmac::<Sha256>::new_from_slice(&self.cache_key).expect("valid HMAC key");
        digest.update(username.as_bytes());
        digest.update(b":");
        digest.update(password.as_bytes());
        let key = (ip, digest.finalize().into_bytes().into());
        let now = Instant::now();
        let cached = self.verified.lock().unwrap().get(&key).copied();
        if let Some(entry) = cached.filter(|entry| entry.expires > now) {
            // Heartbeats avoid password hashing but still honor credential changes and account deletion.
            let active = sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS (SELECT 1 FROM accounts
                 WHERE id = $1 AND credential_version = $2 AND NOT must_change_password)",
            )
            .bind(entry.user)
            .bind(entry.version)
            .fetch_one(&app.db)
            .await?;
            if active {
                return Ok((entry.user, Request::from_parts(parts, body)));
            }
        }

        let identity = auth::authenticate(app, ip, &username, password).await?;
        identity.active()?;
        let mut verified = self.verified.lock().unwrap();
        if verified.len() >= MAX_VERIFIED_CREDENTIALS
            && let Some(oldest) = verified
                .iter()
                .min_by_key(|(_, entry)| entry.expires)
                .map(|(key, _)| *key)
        {
            verified.remove(&oldest);
        }
        verified.insert(
            key,
            Verified {
                user: identity.user.id,
                version: identity.user.credential_version,
                expires: now + CREDENTIAL_TTL,
            },
        );
        Ok((identity.user.id, Request::from_parts(parts, body)))
    }
}

pub(crate) fn routes(app: &App) -> Router<App> {
    app.watch_together
        .rooms
        .routes()
        .route_layer(middleware::from_fn_with_state(app.clone(), authenticate))
}

async fn authenticate(State(app): State<App>, request: Request, next: Next) -> Result<Response> {
    let (user, mut request) = app.watch_together.authenticate(&app, request).await?;
    request.extensions_mut().insert(AccountId(user.as_u128()));
    Ok(next.run(request).await)
}
