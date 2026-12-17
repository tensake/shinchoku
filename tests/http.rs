use std::{
    io::{Cursor, Read},
    net::SocketAddr,
};

use axum::{
    Router,
    body::{Body, to_bytes},
    extract::ConnectInfo,
    http::{Method, Request, StatusCode, header},
    response::Response,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use shinchoku::{Config, initialize, router};
use sqlx::PgPool;
use tower::ServiceExt;

const ORIGIN: &str = "http://localhost:1040";
const RECOVERY: &str = "temporary admin recovery";
const ADMIN: (&str, &str) = ("admin", "a new admin password");
const INITIAL: (&str, &str) = ("learner", "temporary learner password");
const LEARNER: (&str, &str) = ("learner", "a new learner password");
const OTHER: (&str, &str) = ("another", "another new password");
const PEER: &str = "127.0.0.1:8080";

async fn app(db: PgPool) -> Router {
    router(
        initialize(
            db,
            Config {
                public_origin: ORIGIN.into(),
                trusted_proxy: None,
                recovery_password: Some(RECOVERY.into()),
            },
        )
        .await
        .unwrap(),
    )
}

fn request(method: Method, path: &str, peer: &str) -> axum::http::request::Builder {
    Request::builder()
        .method(method)
        .uri(path)
        .extension(ConnectInfo(peer.parse::<SocketAddr>().unwrap()))
}

async fn api(
    app: &Router,
    method: Method,
    path: &str,
    credentials: Option<(&str, &str)>,
    data: Option<Value>,
) -> Response {
    let mut request = request(method, path, PEER);
    if let Some((username, password)) = credentials {
        request = request.header(
            header::AUTHORIZATION,
            format!(
                "Basic {}",
                STANDARD.encode(format!("{username}:{password}"))
            ),
        );
    }
    let body = match data {
        Some(data) => {
            request = request.header(header::CONTENT_TYPE, "application/json");
            Body::from(data.to_string())
        }
        None => Body::empty(),
    };
    app.clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap()
}

async fn expect(response: Response, status: StatusCode) -> Vec<u8> {
    let actual = response.status();
    let body = to_bytes(response.into_body(), 20 * 1024 * 1024)
        .await
        .unwrap()
        .to_vec();
    assert_eq!(actual, status, "{}", String::from_utf8_lossy(&body));
    body
}

async fn json_body(response: Response, status: StatusCode) -> Value {
    serde_json::from_slice(&expect(response, status).await).unwrap()
}

async fn change(app: &Router, credentials: (&str, &str), new_password: &str) {
    expect(
        api(
            app,
            Method::POST,
            "/api/v1/me/password",
            Some(credentials),
            Some(json!({"current_password": credentials.1, "password": new_password})),
        )
        .await,
        StatusCode::NO_CONTENT,
    )
    .await;
}

async fn create(app: &Router, username: &str, temporary: &str) -> Value {
    json_body(
        api(
            app,
            Method::POST,
            "/api/v1/admin/users",
            Some(ADMIN),
            Some(json!({"username": username, "display_name": username, "password": temporary})),
        )
        .await,
        StatusCode::CREATED,
    )
    .await
}

fn assert_chart_reading(page: &str, date: chrono::NaiveDate, value: &str) {
    let date = date.format("%d %b %Y");
    assert!(page.contains(&format!(r#"<th scope="row">{date}</th><td>{value}</td>"#)));
}

#[sqlx::test(migrations = false)]
#[ignore = "requires DATABASE_URL pointing to a disposable PostgreSQL server"]
async fn client_sync_revision_order_and_conflicts(db: PgPool) {
    let app = app(db).await;
    change(&app, ("admin", RECOVERY), ADMIN.1).await;
    create(&app, INITIAL.0, INITIAL.1).await;
    change(&app, INITIAL, LEARNER.1).await;

    let push = |path, expected_revision, value| {
        api(
            &app,
            Method::PUT,
            path,
            Some(LEARNER),
            Some(json!({"expected_revision": expected_revision, "payload": {"value": value}})),
        )
    };
    let study = "/api/v1/sync/miiru/study";
    let settings = "/api/v1/sync/miiru/settings";
    let created = json_body(push(study, 0, 1).await, StatusCode::OK).await;
    assert_eq!(created["revision"], 1);
    let initial = json_body(
        api(&app, Method::GET, "/api/v1/sync/miiru", Some(LEARNER), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(initial["latest_revision"], 1);
    assert_eq!(initial["categories"]["study"]["payload"]["value"], 1);

    let created = json_body(push(settings, 0, 2).await, StatusCode::OK).await;
    assert_eq!(created["revision"], 2);
    let delta = json_body(
        api(
            &app,
            Method::GET,
            "/api/v1/sync/miiru?since=1",
            Some(LEARNER),
            None,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(delta["latest_revision"], 2);
    assert!(delta["categories"].get("study").is_none());
    assert_eq!(delta["categories"]["settings"]["payload"]["value"], 2);

    let (first, second) = tokio::join!(push(study, 1, 3), push(study, 1, 4));
    let (winner, loser, value) = if first.status() == StatusCode::OK {
        (first, second, 3)
    } else {
        (second, first, 4)
    };
    assert_eq!(json_body(winner, StatusCode::OK).await["revision"], 3);
    expect(loser, StatusCode::CONFLICT).await;
    let delta = json_body(
        api(
            &app,
            Method::GET,
            "/api/v1/sync/miiru?since=2",
            Some(LEARNER),
            None,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(delta["latest_revision"], 3);
    assert_eq!(delta["categories"]["study"]["payload"]["value"], value);
    assert!(delta["categories"].get("settings").is_none());

    let snapshot = json!({"entries": [{"word": "進捗", "note": "\"}\n"}, null, true]});
    for (payload, status) in [
        (json!([1, 2]), StatusCode::BAD_REQUEST),
        (snapshot.clone(), StatusCode::OK),
    ] {
        expect(
            api(
                &app,
                Method::PUT,
                settings,
                Some(LEARNER),
                Some(json!({"expected_revision": 2, "payload": payload})),
            )
            .await,
            status,
        )
        .await;
    }
    let full = json_body(
        api(&app, Method::GET, "/api/v1/sync/miiru", Some(LEARNER), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(full["latest_revision"], 4);
    assert_eq!(full["categories"]["settings"]["payload"], snapshot);
    assert_eq!(full["categories"]["study"]["payload"]["value"], value);

    let other_account = json_body(
        api(&app, Method::GET, "/api/v1/sync/miiru", Some(ADMIN), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        other_account,
        json!({"latest_revision": 0, "categories": {}})
    );
}

#[sqlx::test(migrations = false)]
#[ignore = "requires DATABASE_URL pointing to a disposable PostgreSQL server"]
async fn client_sync_limits_categories_across_clients(db: PgPool) {
    let app = app(db.clone()).await;
    change(&app, ("admin", RECOVERY), ADMIN.1).await;
    sqlx::query(
        "INSERT INTO client_sync_state (user_id, client, category, revision)
         SELECT id, 'miiru', 'category-' || number, number
         FROM accounts CROSS JOIN generate_series(1, 16) AS number WHERE username = 'admin'",
    )
    .execute(&db)
    .await
    .unwrap();

    expect(
        api(
            &app,
            Method::PUT,
            "/api/v1/sync/another-client/settings",
            Some(ADMIN),
            Some(json!({"expected_revision": 0, "payload": {}})),
        )
        .await,
        StatusCode::CONFLICT,
    )
    .await;
    let updated = json_body(
        api(
            &app,
            Method::PUT,
            "/api/v1/sync/miiru/category-1",
            Some(ADMIN),
            Some(json!({"expected_revision": 1, "payload": {"updated": true}})),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(updated["revision"], 17);
}

#[sqlx::test(migrations = false)]
#[ignore = "requires DATABASE_URL pointing to a disposable PostgreSQL server"]
async fn backup_preserves_large_private_logs_in_order(db: PgPool) {
    let app = app(db.clone()).await;
    change(&app, ("admin", RECOVERY), ADMIN.1).await;
    let learner = create(&app, INITIAL.0, INITIAL.1).await;
    let user = uuid::Uuid::parse_str(learner["id"].as_str().unwrap()).unwrap();
    change(&app, INITIAL, LEARNER.1).await;
    sqlx::query("UPDATE accounts SET private_logs_enabled = true WHERE id = $1")
        .bind(user)
        .execute(&db)
        .await
        .unwrap();

    // A single encrypted line can exceed the 64 KiB queue threshold. Identical
    // timestamps also exercise the UUID tie-break across many queued chunks.
    sqlx::query(
        "INSERT INTO private_logs (id, user_id, external_id, nonce, ciphertext, created_at)
         SELECT ('00000000-0000-0000-0000-' || lpad(n::text, 12, '0'))::uuid,
                $1, 'backup-fixture-' || n, repeat('A', 16),
                repeat('a', CASE WHEN n % 17 = 0 THEN 90000 ELSE 24 END),
                '2026-01-01T00:00:00Z'::timestamptz
         FROM generate_series(1, 403) AS fixture(n)",
    )
    .bind(user)
    .execute(&db)
    .await
    .unwrap();

    let result = api(&app, Method::GET, "/api/v1/me/export", Some(LEARNER), None).await;
    assert_eq!(result.headers()[header::CONTENT_TYPE], "application/zip");
    let bytes = expect(result, StatusCode::OK).await;
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();

    let mut private_logs = String::new();
    archive
        .by_name("private-logs.ndjson")
        .unwrap()
        .read_to_string(&mut private_logs)
        .unwrap();
    assert!(private_logs.ends_with('\n'));
    let large = "a".repeat(90_000);
    let small = "a".repeat(24);
    let mut lines = private_logs.lines();
    for n in (1..=403).rev() {
        let record: Value = serde_json::from_str(lines.next().unwrap()).unwrap();
        assert_eq!(record["external_id"], format!("backup-fixture-{n}"));
        assert_eq!(record["nonce"], "AAAAAAAAAAAAAAAA");
        assert_eq!(
            record["ciphertext"],
            if n % 17 == 0 {
                large.as_str()
            } else {
                small.as_str()
            }
        );
    }
    assert!(lines.next().is_none());

    for file in ["events.ndjson", "telemetry.ndjson"] {
        assert_eq!(archive.by_name(file).unwrap().size(), 0);
    }
}

#[sqlx::test(migrations = false)]
#[ignore = "requires DATABASE_URL pointing to a disposable PostgreSQL server"]
async fn learning_api_and_privacy(db: PgPool) {
    let app = app(db).await;
    let response = api(&app, Method::GET, "/api/v1/me", None, None).await;
    assert!(response.headers().get(header::WWW_AUTHENTICATE).is_some());
    expect(response, StatusCode::UNAUTHORIZED).await;
    expect(
        api(
            &app,
            Method::GET,
            "/api/v1/admin/users",
            Some(("admin", RECOVERY)),
            None,
        )
        .await,
        StatusCode::FORBIDDEN,
    )
    .await;
    change(&app, ("admin", RECOVERY), ADMIN.1).await;
    let user = create(&app, INITIAL.0, INITIAL.1).await;
    assert_eq!(user["must_change_password"], true);
    assert_eq!(user["public_share"], false);
    assert!(user.get("password_hash").is_none());
    let user_id = user["id"].as_str().unwrap();
    expect(
        api(&app, Method::GET, "/api/v1/logs", Some(INITIAL), None).await,
        StatusCode::FORBIDDEN,
    )
    .await;
    change(&app, INITIAL, LEARNER.1).await;
    expect(
        api(&app, Method::GET, "/api/v1/me", Some(INITIAL), None).await,
        StatusCode::UNAUTHORIZED,
    )
    .await;
    create(&app, OTHER.0, "another temp password").await;
    change(&app, (OTHER.0, "another temp password"), OTHER.1).await;
    expect(
        api(
            &app,
            Method::GET,
            "/api/v1/admin/users",
            Some(LEARNER),
            None,
        )
        .await,
        StatusCode::FORBIDDEN,
    )
    .await;

    let custom = json_body(
        api(
            &app,
            Method::POST,
            "/api/v1/metrics",
            Some(LEARNER),
            Some(json!({"key": "lessons", "label": "Lessons", "unit": "count"})),
        )
        .await,
        StatusCode::CREATED,
    )
    .await;
    assert_eq!(custom["kind"], "custom");
    let entry = json!({"metric":"watch_time","amount":2.5,"source":"miiru","external_id":"episode-1",
        "occurred_at":"2026-11-16T01:00:00.123456789Z","metadata":{"private":"episode title"}});
    let event = json_body(
        api(
            &app,
            Method::POST,
            "/api/v1/add_log",
            Some(LEARNER),
            Some(entry.clone()),
        )
        .await,
        StatusCode::CREATED,
    )
    .await;
    let event_id = event["id"].as_str().unwrap();
    let retry = json_body(
        api(
            &app,
            Method::POST,
            "/api/v1/logs",
            Some(LEARNER),
            Some(entry),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(retry, event);
    expect(api(&app, Method::POST, "/api/v1/logs", Some(LEARNER),
        Some(json!({"metric":"watch_time","amount":3,"source":"miiru","external_id":"episode-1"}))).await, StatusCode::CONFLICT).await;

    for (metric, amount, at) in [
        ("vocabulary", 7500, "2026-11-15T16:00:00Z"),
        ("grammar", 20, "2026-11-15T16:00:00Z"),
        ("grammar", 50, "2026-11-16T16:00:00Z"),
    ] {
        expect(
            api(
                &app,
                Method::POST,
                "/api/v1/logs",
                Some(LEARNER),
                Some(json!({"metric":metric,"amount":amount,"occurred_at":at,"source":"anki"})),
            )
            .await,
            StatusCode::CREATED,
        )
        .await;
    }
    let listed = json_body(
        api(
            &app,
            Method::GET,
            "/api/v1/list_log?max=1&offset=1&source=anki",
            Some(LEARNER),
            None,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(listed["logs"].as_array().unwrap().len(), 1);
    assert_eq!(listed["next_offset"], 2);
    assert_eq!(listed["logs"][0]["source"], "anki");
    let totals = json_body(
        api(
            &app,
            Method::GET,
            "/api/v1/metrics/totals?metric=grammar",
            Some(LEARNER),
            None,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(totals[0]["value"].as_f64(), Some(50.0));
    assert_eq!(totals[0]["events"], 2);
    let daily = json_body(
        api(
            &app,
            Method::GET,
            "/api/v1/metrics/daily?metric=watch_time&from=2026-11-15&to=2026-11-18",
            Some(LEARNER),
            None,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let points = daily["points"].as_array().unwrap();
    assert_eq!(points.len(), 3);
    assert_eq!(points[0]["value"].as_f64(), Some(0.0));
    assert_eq!(points[1]["value"].as_f64(), Some(2.5));
    let progress = json_body(
        api(
            &app,
            Method::GET,
            "/api/v1/progress/japanese",
            Some(LEARNER),
            None,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(progress["percentage"].as_f64(), Some(44.5));
    let progress = json_body(
        api(
            &app,
            Method::GET,
            "/api/japanese-progress?vocabulary=15000&kanji=2136&grammar=100",
            Some(LEARNER),
            None,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(progress["stage"]["stage"], 34);
    expect(
        api(
            &app,
            Method::GET,
            &format!("/api/v1/get_log?id={event_id}"),
            Some(OTHER),
            None,
        )
        .await,
        StatusCode::NOT_FOUND,
    )
    .await;
    expect(
        api(
            &app,
            Method::PATCH,
            &format!("/api/v1/logs/{event_id}"),
            Some(OTHER),
            Some(json!({"amount": 1})),
        )
        .await,
        StatusCode::NOT_FOUND,
    )
    .await;
    expect(
        api(
            &app,
            Method::POST,
            "/api/v1/delete_log",
            Some(OTHER),
            Some(json!({"ids":[event_id]})),
        )
        .await,
        StatusCode::NOT_FOUND,
    )
    .await;
    let edited = json_body(
        api(
            &app,
            Method::PATCH,
            &format!("/api/v1/update_log?id={event_id}"),
            Some(LEARNER),
            Some(json!({"amount": 1.25})),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(edited["amount"].as_f64(), Some(1.25));
    let public_path = format!("/api/v1/public/{user_id}");
    expect(
        api(&app, Method::GET, &public_path, None, None).await,
        StatusCode::NOT_FOUND,
    )
    .await;
    expect(
        api(
            &app,
            Method::PUT,
            "/api/v1/me/sharing",
            Some(LEARNER),
            Some(json!({"public_share":true})),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let public = json_body(
        api(&app, Method::GET, &public_path, None, None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(public["id"], user_id);
    for key in ["username", "password_hash", "logs", "metadata"] {
        assert!(public.get(key).is_none());
    }

    let imported = json!({"version":1,"display_name":"Updated name","theme":"rose-pine","language":"ja","progress_preset":"viiset"});
    assert_eq!(
        json_body(
            api(
                &app,
                Method::PUT,
                "/api/v1/me/settings",
                Some(LEARNER),
                Some(imported.clone())
            )
            .await,
            StatusCode::OK
        )
        .await,
        imported
    );
    let updated = json_body(
        api(&app, Method::GET, "/api/v1/me", Some(LEARNER), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(updated["id"], user_id);
    assert_eq!(updated["public_share"], true);
    let legacy = json_body(
        api(
            &app,
            Method::GET,
            "/api/japanese-progress?vocabulary=15000&kanji=2136&grammar=100",
            Some(LEARNER),
            None,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(legacy["preset"], "tenset");

    let export = expect(
        api(&app, Method::GET, "/api/v1/me/export", Some(LEARNER), None).await,
        StatusCode::OK,
    )
    .await;
    let mut archive = zip::ZipArchive::new(Cursor::new(export)).unwrap();
    let mut account = String::new();
    archive
        .by_name("account.json")
        .unwrap()
        .read_to_string(&mut account)
        .unwrap();
    assert!(account.contains("Updated name"));
    assert!(!account.contains("password_hash"));
    let mut events = String::new();
    archive
        .by_name("events.ndjson")
        .unwrap()
        .read_to_string(&mut events)
        .unwrap();
    assert_eq!(events.lines().count(), 4);
    assert!(events.contains("episode title"));

    expect(
        api(
            &app,
            Method::DELETE,
            "/api/v1/delete_log",
            Some(LEARNER),
            Some(json!({"ids":[event_id,"499bcd0f-b064-482e-bebf-e14561ed9fdf"]})),
        )
        .await,
        StatusCode::NOT_FOUND,
    )
    .await;
    expect(
        api(
            &app,
            Method::GET,
            &format!("/api/v1/logs/{event_id}"),
            Some(LEARNER),
            None,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    expect(
        api(
            &app,
            Method::DELETE,
            &format!("/api/v1/logs/{event_id}"),
            Some(LEARNER),
            None,
        )
        .await,
        StatusCode::NO_CONTENT,
    )
    .await;
    let admin_path = format!("/api/v1/admin/users/{user_id}");
    expect(
        api(
            &app,
            Method::GET,
            &format!("{admin_path}/stats"),
            Some(ADMIN),
            None,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    expect(
        api(&app, Method::DELETE, &admin_path, Some(ADMIN), None).await,
        StatusCode::NO_CONTENT,
    )
    .await;
    expect(
        api(&app, Method::GET, &public_path, None, None).await,
        StatusCode::NOT_FOUND,
    )
    .await;
}

async fn web(
    app: &Router,
    method: Method,
    path: &str,
    cookie: Option<&str>,
    origin: Option<&str>,
    form: &str,
    peer: &str,
) -> Response {
    let mut request = request(method, path, peer);
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    if let Some(origin) = origin {
        request = request.header(header::ORIGIN, origin);
    }
    app.clone()
        .oneshot(
            request
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(form.to_owned()))
                .unwrap(),
        )
        .await
        .unwrap()
}

#[sqlx::test(migrations = false)]
#[ignore = "requires DATABASE_URL pointing to a disposable PostgreSQL server"]
async fn browser_session_setup_and_rate_limit(db: PgPool) {
    let app = app(db).await;
    let response = web(&app, Method::GET, "/", None, None, "", PEER).await;
    assert_eq!(response.headers()[header::LOCATION], "/login");
    let login_form = "username=admin&password=temporary+admin+recovery";
    let response = web(
        &app,
        Method::POST,
        "/login",
        None,
        Some("https://example.org"),
        login_form,
        PEER,
    )
    .await;
    expect(response, StatusCode::FORBIDDEN).await;
    let response = web(
        &app,
        Method::POST,
        "/login",
        None,
        Some(ORIGIN),
        login_form,
        PEER,
    )
    .await;
    assert_eq!(response.headers()[header::LOCATION], "/settings/password");
    let set_cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(set_cookie.contains("HttpOnly; SameSite=Strict"));
    let cookie = set_cookie.split(';').next().unwrap().to_owned();
    let page = expect(
        web(
            &app,
            Method::GET,
            "/settings/password",
            Some(&cookie),
            None,
            "",
            PEER,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert!(String::from_utf8_lossy(&page).contains("Change your password"));
    for (form, status, message) in [
        (
            "current_password=temporary+admin+recovery&password=temporary+admin+recovery&confirm_password=temporary+admin+recovery",
            StatusCode::BAD_REQUEST,
            "Choose a new password different from your current password",
        ),
        (
            "current_password=temporary+admin+recovery&password=a+new+admin+password&confirm_password=different+new+password",
            StatusCode::BAD_REQUEST,
            "Enter the same new password in both new password fields",
        ),
        (
            "current_password=incorrect+old+password&password=a+new+admin+password&confirm_password=a+new+admin+password",
            StatusCode::UNAUTHORIZED,
            "The current password could not be verified",
        ),
    ] {
        let page = expect(
            web(
                &app,
                Method::POST,
                "/settings/password",
                Some(&cookie),
                Some(ORIGIN),
                form,
                PEER,
            )
            .await,
            status,
        )
        .await;
        let page = String::from_utf8_lossy(&page);
        assert!(page.contains("Change your password"));
        assert!(page.contains("Confirm new password"));
        assert!(page.contains(message));
        assert!(!page.contains(RECOVERY));
        assert!(!page.contains(ADMIN.1));
    }
    let form = "current_password=temporary+admin+recovery&password=a+new+admin+password&confirm_password=a+new+admin+password";
    let response = web(
        &app,
        Method::POST,
        "/settings/password",
        Some(&cookie),
        Some(ORIGIN),
        form,
        PEER,
    )
    .await;
    assert_eq!(response.headers()[header::LOCATION], "/login?changed=true");
    let response = web(&app, Method::GET, "/", Some(&cookie), None, "", PEER).await;
    assert_eq!(response.headers()[header::LOCATION], "/login");

    let response = web(
        &app,
        Method::POST,
        "/login",
        None,
        Some(ORIGIN),
        "username=admin&password=a+new+admin+password",
        PEER,
    )
    .await;
    let cookie = response.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    let dashboard = expect(
        web(&app, Method::GET, "/", Some(&cookie), None, "", PEER).await,
        StatusCode::OK,
    )
    .await;
    assert!(String::from_utf8_lossy(&dashboard).contains("Learning dashboard"));
    let response = web(
        &app,
        Method::POST,
        "/settings/appearance",
        Some(&cookie),
        Some(ORIGIN),
        "theme=catppuccin",
        PEER,
    )
    .await;
    assert_eq!(
        response.headers()[header::LOCATION],
        "/settings/appearance?saved=true"
    );
    let page = expect(
        web(
            &app,
            Method::GET,
            "/settings/appearance",
            Some(&cookie),
            None,
            "",
            PEER,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert!(String::from_utf8_lossy(&page).contains("data-ak-theme=\"catppuccin-mocha\""));
    let settings = json!({
        "version": 1, "display_name": "Updated through the browser",
        "theme": "tokyo-night", "language": "ja", "progress_preset": "tenset"
    });
    let upload = format!(
        "--boundary\r\nContent-Disposition: form-data; name=\"settings\"; filename=\"settings.json\"\r\nContent-Type: application/json\r\n\r\n{settings}\r\n--boundary--\r\n"
    );
    let response = app
        .clone()
        .oneshot(
            request(Method::POST, "/settings/backup/import", PEER)
                .header(header::COOKIE, &cookie)
                .header(header::ORIGIN, ORIGIN)
                .header(
                    header::CONTENT_TYPE,
                    "multipart/form-data; boundary=boundary",
                )
                .body(Body::from(upload))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        response.headers()[header::LOCATION],
        "/settings/backup?saved=true"
    );
    let file = expect(
        web(
            &app,
            Method::GET,
            "/settings/backup/settings.json",
            Some(&cookie),
            None,
            "",
            PEER,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(serde_json::from_slice::<Value>(&file).unwrap(), settings);

    let response = web(
        &app,
        Method::POST,
        "/logout",
        Some(&cookie),
        Some(ORIGIN),
        "",
        PEER,
    )
    .await;
    assert_eq!(response.headers()[header::LOCATION], "/login");
    assert_eq!(
        web(&app, Method::GET, "/", Some(&cookie), None, "", PEER)
            .await
            .headers()[header::LOCATION],
        "/login"
    );

    let bad = "username=admin&password=wrong";
    for _ in 0..10 {
        expect(
            web(
                &app,
                Method::POST,
                "/login",
                None,
                Some(ORIGIN),
                bad,
                "127.0.0.2:8080",
            )
            .await,
            StatusCode::UNAUTHORIZED,
        )
        .await;
    }
    let response = web(
        &app,
        Method::POST,
        "/login",
        None,
        Some(ORIGIN),
        bad,
        "127.0.0.2:8080",
    )
    .await;
    assert!(
        response.headers()[header::RETRY_AFTER]
            .to_str()
            .unwrap()
            .parse::<u64>()
            .unwrap()
            > 0
    );
    expect(response, StatusCode::TOO_MANY_REQUESTS).await;
    let response = web(
        &app,
        Method::POST,
        "/login",
        None,
        Some(ORIGIN),
        bad,
        "127.0.0.3:8080",
    )
    .await;
    expect(response, StatusCode::UNAUTHORIZED).await;
}

#[sqlx::test(migrations = false)]
#[ignore = "requires DATABASE_URL pointing to a disposable PostgreSQL server"]
async fn production_transport_requires_the_trusted_proxy(db: PgPool) {
    let app = router(
        initialize(
            db,
            Config {
                public_origin: "https://learn.example.org".into(),
                trusted_proxy: Some("127.0.0.1".parse().unwrap()),
                recovery_password: Some(RECOVERY.into()),
            },
        )
        .await
        .unwrap(),
    );
    for (peer, proto) in [(PEER, "http"), ("127.0.0.2:8080", "https")] {
        let response = app
            .clone()
            .oneshot(
                request(Method::GET, "/login", peer)
                    .header("x-forwarded-proto", proto)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        expect(response, StatusCode::FORBIDDEN).await;
    }
    let login = request(Method::POST, "/login", PEER)
        .header("x-forwarded-proto", "https")
        .header("x-real-ip", "192.0.2.1")
        .header(header::ORIGIN, "https://learn.example.org")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(
            "username=admin&password=temporary+admin+recovery",
        ))
        .unwrap();
    let response = app.oneshot(login).await.unwrap();
    assert_eq!(response.headers()[header::LOCATION], "/settings/password");
    let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie.starts_with("__Host-shinchoku="));
    assert!(cookie.ends_with("; Secure"));
}

#[sqlx::test(migrations = false)]
#[ignore = "requires DATABASE_URL pointing to a disposable PostgreSQL server"]
async fn custom_metrics_and_chart_history(db: PgPool) {
    let app = app(db).await;
    change(&app, ("admin", RECOVERY), ADMIN.1).await;

    let custom = json!({"metric":"podcast_sessions","metric_unit":"count",
        "metric_label":"Podcast sessions","amount":1,"source":"test-source"});
    expect(
        api(
            &app,
            Method::POST,
            "/api/v1/logs",
            Some(ADMIN),
            Some(custom.clone()),
        )
        .await,
        StatusCode::CREATED,
    )
    .await;
    let bad =
        json!({"metric":"bad_metric","metric_unit":"count","amount":1.5,"source":"test-source"});
    expect(
        api(&app, Method::POST, "/api/v1/logs", Some(ADMIN), Some(bad)).await,
        StatusCode::BAD_REQUEST,
    )
    .await;
    let mut conflicting = custom.clone();
    conflicting["metric_unit"] = json!("hours");
    expect(
        api(
            &app,
            Method::POST,
            "/api/v1/logs",
            Some(ADMIN),
            Some(conflicting),
        )
        .await,
        StatusCode::CONFLICT,
    )
    .await;
    let metrics = json_body(
        api(&app, Method::GET, "/api/v1/metrics", Some(ADMIN), None).await,
        StatusCode::OK,
    )
    .await;
    assert!(
        metrics
            .as_array()
            .unwrap()
            .iter()
            .any(|metric| metric["key"] == "podcast_sessions"
                && metric["kind"] == "custom"
                && metric["label"] == "Podcast sessions")
    );
    assert!(
        !metrics
            .as_array()
            .unwrap()
            .iter()
            .any(|metric| metric["key"] == "bad_metric")
    );

    let today = chrono::Utc::now().date_naive();
    let yesterday = today.pred_opt().unwrap();
    let earlier = yesterday.pred_opt().unwrap();
    let before_window = today.checked_sub_days(chrono::Days::new(9)).unwrap();
    for (metric, amount, day, baseline) in [
        ("vocabulary", 100, before_window, false),
        ("vocabulary", 2500, yesterday, true),
        ("vocabulary", 5, today, false),
        ("grammar", 40, before_window, false),
        ("grammar", 55, earlier, false),
        ("grammar", 50, today, false),
    ] {
        let data = json!({"metric":metric,"amount":amount,"source":"anki","language":"ja",
            "occurred_at":format!("{day}T00:00:00Z"),"metadata":{"baseline":baseline}});
        expect(
            api(&app, Method::POST, "/api/v1/logs", Some(ADMIN), Some(data)).await,
            StatusCode::CREATED,
        )
        .await;
    }
    let tomorrow = today.succ_opt().unwrap();
    let history = format!("/api/v1/metrics/history?language=ja&from={earlier}&to={tomorrow}");
    for (metric, expected) in [
        ("vocabulary", vec![100.0, 2600.0, 2605.0]),
        ("grammar", vec![55.0, 55.0, 50.0]),
    ] {
        let series = json_body(
            api(
                &app,
                Method::GET,
                &format!("{history}&metric={metric}"),
                Some(ADMIN),
                None,
            )
            .await,
            StatusCode::OK,
        )
        .await;
        let values: Vec<_> = series["points"]
            .as_array()
            .unwrap()
            .iter()
            .map(|point| point["value"].as_f64().unwrap())
            .collect();
        assert_eq!(values, expected);
    }

    let signed_in = web(
        &app,
        Method::POST,
        "/login",
        None,
        Some(ORIGIN),
        "username=admin&password=a+new+admin+password",
        PEER,
    )
    .await;
    let cookie = signed_in.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let page = expect(
        web(&app, Method::GET, "/", Some(cookie), None, "", PEER).await,
        StatusCode::OK,
    )
    .await;
    let page = String::from_utf8(page).unwrap();
    assert!(page.contains("data-ak-carousel-track"));
    assert!(page.contains("data-ak-chart=\"column\""));
    assert!(page.contains("data-ak-counter=\"\""));
    assert!(page.contains("data-ak-log="));
    assert_chart_reading(&page, today, "5");
    assert_chart_reading(&page, yesterday, "0");
    let page = expect(
        web(
            &app,
            Method::GET,
            "/?metric=grammar",
            Some(cookie),
            None,
            "",
            PEER,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let page = String::from_utf8(page).unwrap();
    assert_chart_reading(&page, earlier, "15 pp");
    assert_chart_reading(&page, today, "-5 pp");

    let page = expect(
        web(
            &app,
            Method::GET,
            "/settings/data",
            Some(cookie),
            None,
            "",
            PEER,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert!(String::from_utf8_lossy(&page).contains("Podcast sessions"));
    assert!(String::from_utf8_lossy(&page).contains(r#"href="/entries""#));
    let manual_path = "/entries";
    for (metric, amount, baseline) in [
        ("vocabulary", "3000", "&mode=checkpoint"),
        ("watch_time", "2.5", ""),
        ("grammar", "0", ""),
        ("podcast_sessions", "4", ""),
    ] {
        let id = uuid::Uuid::new_v4();
        let form = format!(
            "request_id={id}&metric={metric}&amount={amount}&language=ja&occurred_at=2026-05-17T12%3A30&note=Past+learning{baseline}"
        );
        for _ in 0..2 {
            let response = web(
                &app,
                Method::POST,
                manual_path,
                Some(cookie),
                Some(ORIGIN),
                &form,
                PEER,
            )
            .await;
            assert_eq!(
                response.headers()[header::LOCATION],
                "/entries?entry_added=true"
            );
        }
    }
    let manual = json_body(
        api(
            &app,
            Method::GET,
            "/api/v1/logs?source=manual",
            Some(ADMIN),
            None,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let events = manual["logs"].as_array().unwrap();
    assert_eq!(events.len(), 4);
    assert!(
        events
            .iter()
            .all(|event| event["occurred_at"] == "2026-05-17T12:30:00Z"
                && event["metadata"]["note"] == "Past learning")
    );
    let vocabulary = events
        .iter()
        .find(|event| event["metric"] == "vocabulary")
        .unwrap();
    assert_eq!(vocabulary["amount"].as_f64(), Some(3000.0));
    assert_eq!(vocabulary["metadata"]["checkpoint"], true);
    let browser_path = "/entries?source=manual&metric=vocabulary&q=past+learning";
    let browser = expect(
        web(
            &app,
            Method::GET,
            browser_path,
            Some(cookie),
            None,
            "",
            PEER,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let browser = String::from_utf8(browser).unwrap();
    assert!(browser.contains("Browse entries") && browser.contains("Past learning"));
    assert!(browser.contains(r#"data-live-filter="entry-results""#));
    assert!(browser.contains(r#"id="entry-search""#));
    assert!(browser.contains("data-confirm-delete") && browser.contains("/assets/icons.svg#trash"));
    let id = vocabulary["id"].as_str().unwrap();
    assert!(browser.contains(&format!("/entries/{id}/delete")));
    let amount_results = expect(
        web(
            &app,
            Method::GET,
            "/entries?source=manual&q=3%2C000",
            Some(cookie),
            None,
            "",
            PEER,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert!(String::from_utf8_lossy(&amount_results).contains(&format!("/entries/{id}/delete")));

    let delete_url =
        format!("/entries/{id}/delete?source=manual&metric=vocabulary&q=past+learning");
    let response = web(
        &app,
        Method::POST,
        &delete_url,
        Some(cookie),
        Some(ORIGIN),
        "",
        PEER,
    )
    .await;
    let location = response.headers()[header::LOCATION].to_str().unwrap();
    assert!(location.contains("entry_deleted=true") && location.ends_with("#entries"));
    assert!(location.contains("q=past+learning"));
    expect(
        api(
            &app,
            Method::GET,
            &format!("/api/v1/logs/{id}"),
            Some(ADMIN),
            None,
        )
        .await,
        StatusCode::NOT_FOUND,
    )
    .await;

    let id = uuid::Uuid::new_v4();
    let form = format!(
        "request_id={id}&metric=vocabulary&amount=1.25&language=ja&occurred_at=2026-05-17T12%3A30&note="
    );
    let error = expect(
        web(
            &app,
            Method::POST,
            manual_path,
            Some(cookie),
            Some(ORIGIN),
            &form,
            PEER,
        )
        .await,
        StatusCode::BAD_REQUEST,
    )
    .await;
    let error = String::from_utf8(error).unwrap();
    assert!(error.contains("Count amounts must be whole numbers"));
    assert!(error.contains("value=\"1.25\""));

    let response = web(
        &app,
        Method::POST,
        "/settings/data/podcast_sessions/remove",
        Some(cookie),
        Some(ORIGIN),
        "",
        PEER,
    )
    .await;
    assert_eq!(
        response.headers()[header::LOCATION],
        "/settings/data?saved=true"
    );
    expect(
        web(
            &app,
            Method::POST,
            "/settings/data/vocabulary/remove",
            Some(cookie),
            Some(ORIGIN),
            "",
            PEER,
        )
        .await,
        StatusCode::FORBIDDEN,
    )
    .await;
    let removed_logs = json_body(
        api(
            &app,
            Method::GET,
            "/api/v1/logs?metric=podcast_sessions",
            Some(ADMIN),
            None,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(removed_logs["logs"], json!([]));
    expect(
        api(
            &app,
            Method::POST,
            "/api/v1/logs",
            Some(ADMIN),
            Some(custom.clone()),
        )
        .await,
        StatusCode::FORBIDDEN,
    )
    .await;
    let response = web(
        &app,
        Method::POST,
        "/settings/data/podcast_sessions/allow",
        Some(cookie),
        Some(ORIGIN),
        "",
        PEER,
    )
    .await;
    assert_eq!(
        response.headers()[header::LOCATION],
        "/settings/data?saved=true"
    );
    expect(
        api(
            &app,
            Method::POST,
            "/api/v1/logs",
            Some(ADMIN),
            Some(custom),
        )
        .await,
        StatusCode::CREATED,
    )
    .await;

    let usage = web(&app, Method::GET, "/docs", None, None, "", PEER).await;
    assert_eq!(usage.headers()[header::LOCATION], "/docs/usage");
    let docs = expect(
        web(&app, Method::GET, "/docs/api", None, None, "", PEER).await,
        StatusCode::OK,
    )
    .await;
    let docs = String::from_utf8(docs).unwrap();
    assert!(docs.contains("Documentation pages") && docs.contains("metric_unit"));
    assert!(!docs.contains("<h3>Server configuration</h3>"));
}

#[sqlx::test(migrations = false)]
#[ignore = "requires DATABASE_URL pointing to a disposable PostgreSQL server"]
async fn checkpoints_replace_previous_totals_and_reconcile_opening_imports(db: PgPool) {
    let app = app(db).await;
    change(&app, ("admin", RECOVERY), ADMIN.1).await;
    let today = chrono::Utc::now().date_naive();
    let yesterday = today.pred_opt().unwrap();
    let older = yesterday.pred_opt().unwrap();
    let tomorrow = today.succ_opt().unwrap();
    let end = tomorrow.succ_opt().unwrap();
    let events = [
        (format!("{older}T12:00:00Z"), 300, "ja", "sample", json!({})),
        (
            format!("{yesterday}T12:30:00Z"),
            2000,
            "ja",
            "manual",
            json!({"checkpoint":true}),
        ),
        (
            format!("{yesterday}T13:30:00Z"),
            2000,
            "ja",
            "manual",
            json!({"checkpoint":true}),
        ),
        (
            format!("{today}T08:00:00Z"),
            4026,
            "ja",
            "anki",
            json!({"baseline":true}),
        ),
        (format!("{today}T10:00:00Z"), 5, "ja", "anki", json!({})),
        (
            format!("{today}T11:00:00Z"),
            1500,
            "ja",
            "other",
            json!({"baseline":true}),
        ),
        (format!("{today}T11:00:00Z"), 7, "en", "other", json!({})),
    ];
    for (at, amount, language, source, metadata) in events {
        let payload = json!({"metric":"vocabulary","occurred_at":at,"amount":amount,
            "language":language,"source":source,"metadata":metadata});
        expect(
            api(
                &app,
                Method::POST,
                "/api/v1/logs",
                Some(ADMIN),
                Some(payload),
            )
            .await,
            StatusCode::CREATED,
        )
        .await;
    }
    for (language, expected) in [("&language=ja", 4031.0), ("", 4038.0)] {
        let totals = json_body(
            api(
                &app,
                Method::GET,
                &format!("/api/v1/metrics/totals?metric=vocabulary{language}"),
                Some(ADMIN),
                None,
            )
            .await,
            StatusCode::OK,
        )
        .await;
        assert_eq!(totals[0]["value"].as_f64(), Some(expected));
        let history = json_body(
            api(
                &app,
                Method::GET,
                &format!(
                    "/api/v1/metrics/history?metric=vocabulary&from={yesterday}&to={end}{language}"
                ),
                Some(ADMIN),
                None,
            )
            .await,
            StatusCode::OK,
        )
        .await;
        let values: Vec<_> = history["points"]
            .as_array()
            .unwrap()
            .iter()
            .map(|point| point["value"].as_f64().unwrap())
            .collect();
        assert_eq!(values, vec![2000.0, expected, expected]);
        assert_eq!(history["checkpoints"].as_array().unwrap().len(), 1);
        assert_eq!(history["checkpoints"][0]["date"], yesterday.to_string());
        assert_eq!(history["checkpoints"][0]["amount"].as_f64(), Some(2000.0));
    }

    let signed_in = web(
        &app,
        Method::POST,
        "/login",
        None,
        Some(ORIGIN),
        "username=admin&password=a+new+admin+password",
        PEER,
    )
    .await;
    let cookie = signed_in.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let dashboard = expect(
        web(&app, Method::GET, "/", Some(cookie), None, "", PEER).await,
        StatusCode::OK,
    )
    .await;
    let dashboard = String::from_utf8(dashboard).unwrap();
    assert_chart_reading(&dashboard, yesterday, "1700");
    assert_chart_reading(&dashboard, today, "2031");
    let graph = expect(
        web(&app, Method::GET, "/data", Some(cookie), None, "", PEER).await,
        StatusCode::OK,
    )
    .await;
    assert!(String::from_utf8_lossy(&graph).contains(&format!(
        "Latest checkpoint was 2,000 on {}.",
        yesterday.format("%d %b %Y")
    )));

    let reset = json!({"metric":"vocabulary","occurred_at":format!("{tomorrow}T13:00:00Z"),"source":"manual",
        "language":"ja","amount":0,"metadata":{"checkpoint":true}});
    expect(
        api(&app, Method::POST, "/api/v1/logs", Some(ADMIN), Some(reset)).await,
        StatusCode::CREATED,
    )
    .await;
    let totals = json_body(
        api(
            &app,
            Method::GET,
            "/api/v1/metrics/totals?metric=vocabulary&language=ja",
            Some(ADMIN),
            None,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(totals[0]["value"].as_f64(), Some(0.0));
}

#[sqlx::test(migrations = false)]
#[ignore = "requires DATABASE_URL pointing to a disposable PostgreSQL server"]
async fn telemetry_ingestion_insights_and_privacy(db: PgPool) {
    let app = app(db).await;
    change(&app, ("admin", RECOVERY), ADMIN.1).await;
    let learner = create(&app, INITIAL.0, INITIAL.1).await;
    let learner_id = learner["id"].as_str().unwrap();
    change(&app, INITIAL, LEARNER.1).await;
    let endpoint = "/api/v1/telemetry";
    expect(
        api(&app, Method::GET, endpoint, None, None).await,
        StatusCode::UNAUTHORIZED,
    )
    .await;

    let today = chrono::Utc::now().date_naive();
    let earlier = today.pred_opt().unwrap();
    let pause = json!({
        "client": "miiru", "kind": "pause", "occurred_at": format!("{today}T10:00:00.1234567Z"),
        "duration_ms": 5400, "external_id": "pause-1",
        "resource": {"id":"example-3","kind":"episode","title":"Original title","position_ms":480012},
        "metadata": {"reason":"manual"}
    });
    let event = json_body(
        api(
            &app,
            Method::POST,
            endpoint,
            Some(LEARNER),
            Some(pause.clone()),
        )
        .await,
        StatusCode::CREATED,
    )
    .await;
    let id = event["id"].as_str().unwrap();
    assert_eq!(event["client"], "miiru");
    assert_eq!(event["resource"]["position_ms"], 480012);
    assert_eq!(event["language"], "ja");
    assert_eq!(event["occurred_at"], format!("{today}T10:00:00.123456Z"));
    let retry = json_body(
        api(
            &app,
            Method::POST,
            endpoint,
            Some(LEARNER),
            Some(pause.clone()),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(retry, event);
    let mut different = pause;
    different["duration_ms"] = json!(5401);
    expect(
        api(&app, Method::POST, endpoint, Some(LEARNER), Some(different)).await,
        StatusCode::CONFLICT,
    )
    .await;

    let mut missing_term =
        json!({"client":"miiru","kind":"term_mined","occurred_at":format!("{today}T11:00:00Z")});
    expect(
        api(
            &app,
            Method::POST,
            endpoint,
            Some(LEARNER),
            Some(missing_term.clone()),
        )
        .await,
        StatusCode::BAD_REQUEST,
    )
    .await;
    missing_term["term"] = json!("進捗");
    missing_term["resource"] =
        json!({"id":"example-3","kind":"episode","title":"Example, episode 3"});
    let mined = json_body(
        api(
            &app,
            Method::POST,
            endpoint,
            Some(LEARNER),
            Some(missing_term),
        )
        .await,
        StatusCode::CREATED,
    )
    .await;
    let mined_id = mined["id"].as_str().unwrap();

    let resource = json!({"id":"example-3","kind":"episode","title":"Example, episode 3"});
    let examples = [
        json!({"client":"miiru","kind":"activity","duration_ms":120000,"occurred_at":format!("{today}T12:00:00Z"),"resource":resource}),
        json!({"client":"reader_app","kind":"activity","duration_ms":60000,"occurred_at":format!("{earlier}T12:00:00Z"),
               "external_id":"pause-1","resource":{"id":"example-3","kind":"book","title":"Example book"}}),
        json!({"client":"miiru","kind":"reference_lookup","duration_ms":9000,"occurred_at":format!("{today}T13:00:00Z"),"resource":resource}),
    ];
    for data in examples {
        expect(
            api(&app, Method::POST, endpoint, Some(LEARNER), Some(data)).await,
            StatusCode::CREATED,
        )
        .await;
    }
    expect(api(&app, Method::POST, endpoint, Some(LEARNER),
        Some(json!({"client":"miiru","kind":"pause","duration_ms":-1,"occurred_at":format!("{today}T14:00:00Z")}))).await,
        StatusCode::BAD_REQUEST).await;

    let list_path = format!(
        "{endpoint}?client=miiru&resource_id=example-3&resource_kind=episode&from={today}&max=2&offset=1"
    );
    let page = json_body(
        api(&app, Method::GET, &list_path, Some(LEARNER), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(page["events"].as_array().unwrap().len(), 2);
    assert_eq!(page["events"][0]["kind"], "activity");
    assert_eq!(page["events"][1]["id"], mined_id);
    assert_eq!(page["next_offset"], 3);
    let prior = json_body(
        api(
            &app,
            Method::GET,
            &format!("{endpoint}?to={today}"),
            Some(LEARNER),
            None,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(prior["events"].as_array().unwrap().len(), 1);
    assert_eq!(prior["events"][0]["client"], "reader_app");

    let summary = json_body(
        api(
            &app,
            Method::GET,
            "/api/v1/telemetry/summary",
            Some(LEARNER),
            None,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        summary["totals"],
        json!({
            "event_count":5,"active_ms":180000,"pause_count":1,"paused_ms":5400,"terms_mined":1
        })
    );
    assert_eq!(summary["clients"].as_array().unwrap().len(), 2);
    assert_eq!(summary["resources"].as_array().unwrap().len(), 2);
    assert_eq!(summary["resources"][0]["title"], "Example, episode 3");
    assert_eq!(summary["resources"][0]["event_count"], 4);
    let resource_summary = json_body(
        api(
            &app,
            Method::GET,
            "/api/v1/telemetry/summary?client=miiru&kind=pause&resource_title=Original+title",
            Some(LEARNER),
            None,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(resource_summary["totals"]["paused_ms"], 5400);
    assert_eq!(resource_summary["totals"]["active_ms"], 0);

    let event_path = format!("{endpoint}/{id}");
    assert_eq!(
        json_body(
            api(&app, Method::GET, &event_path, Some(LEARNER), None).await,
            StatusCode::OK
        )
        .await,
        event
    );
    for method in [Method::GET, Method::DELETE] {
        expect(
            api(&app, method, &event_path, Some(ADMIN), None).await,
            StatusCode::NOT_FOUND,
        )
        .await;
    }
    let admin_events = json_body(
        api(&app, Method::GET, endpoint, Some(ADMIN), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(admin_events["events"], json!([]));
    let metric = json_body(
        api(
            &app,
            Method::GET,
            "/api/v1/metrics/totals?metric=vocabulary",
            Some(LEARNER),
            None,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(metric[0]["value"].as_f64(), Some(0.0));
    expect(
        api(
            &app,
            Method::PUT,
            "/api/v1/me/sharing",
            Some(LEARNER),
            Some(json!({"public_share":true})),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let shared = expect(
        api(
            &app,
            Method::GET,
            &format!("/api/v1/public/{learner_id}"),
            None,
            None,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert!(!String::from_utf8_lossy(&shared).contains("Example"));
    let admin = expect(
        api(
            &app,
            Method::GET,
            &format!("/api/v1/admin/users/{learner_id}/stats"),
            Some(ADMIN),
            None,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert!(!String::from_utf8_lossy(&admin).contains("Example"));

    let exported = expect(
        api(&app, Method::GET, "/api/v1/me/export", Some(LEARNER), None).await,
        StatusCode::OK,
    )
    .await;
    let mut archive = zip::ZipArchive::new(Cursor::new(exported)).unwrap();
    let mut ndjson = String::new();
    archive
        .by_name("telemetry.ndjson")
        .unwrap()
        .read_to_string(&mut ndjson)
        .unwrap();
    assert_eq!(ndjson.lines().count(), 5);
    assert!(ndjson.contains("進捗") && ndjson.contains(id));

    let signed_in = web(
        &app,
        Method::POST,
        "/login",
        None,
        Some(ORIGIN),
        "username=learner&password=a+new+learner+password",
        PEER,
    )
    .await;
    let cookie = signed_in.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let dashboard = expect(
        web(
            &app,
            Method::GET,
            "/telemetry?client=miiru",
            Some(cookie),
            None,
            "",
            PEER,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let dashboard = String::from_utf8(dashboard).unwrap();
    assert!(dashboard.contains("Recorded activity") && dashboard.contains("Example, episode 3"));
    assert!(dashboard.contains(&format!("/telemetry/{mined_id}")));
    assert!(!dashboard.contains("Example book"));
    let detail = expect(
        web(
            &app,
            Method::GET,
            &format!("/telemetry/{id}"),
            Some(cookie),
            None,
            "",
            PEER,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let detail = String::from_utf8(detail).unwrap();
    assert!(
        detail.contains("Position in resource")
            && detail.contains("480012 ms")
            && detail.contains("reason")
    );
    let docs = expect(
        web(&app, Method::GET, "/docs/telemetry", None, None, "", PEER).await,
        StatusCode::OK,
    )
    .await;
    assert!(String::from_utf8_lossy(&docs).contains("Recommended event kinds"));

    expect(
        api(&app, Method::DELETE, &event_path, Some(LEARNER), None).await,
        StatusCode::NO_CONTENT,
    )
    .await;
    expect(
        api(&app, Method::GET, &event_path, Some(LEARNER), None).await,
        StatusCode::NOT_FOUND,
    )
    .await;
}

#[sqlx::test(migrations = false)]
#[ignore = "requires DATABASE_URL pointing to a disposable PostgreSQL server"]
async fn anime_immersion_search_and_reports(db: PgPool) {
    let app = app(db).await;
    change(&app, ("admin", RECOVERY), ADMIN.1).await;
    let date = chrono::Utc::now().date_naive();
    let source = "http://127.0.0.1:3000/?torrent=abc&file=1&t=3000";
    let resource = json!({"id":"abc:1","kind":"video","title":"Episode 1","position_ms":3000});
    let mined = json!({"client":"miiru","kind":"term_mined","language":"ja",
        "occurred_at":format!("{date}T01:00:00Z"),"term":"進捗","resource":resource,
        "metadata":{"version":1,"anime_key":"first","anime_title":"First",
            "sentence":"進捗を聞かせてください。","source_url":source,"local_hour":19}
    });
    let mut legacy = mined.clone();
    legacy.as_object_mut().unwrap().remove("metadata");
    let mut episode = json!({"client":"miiru","kind":"episode_finished","language":"ja",
        "occurred_at":format!("{date}T02:00:00Z"),"external_id":"watch-1","resource":resource,
        "metadata":{"anime_key":"second","anime_title":"Second","episode":1,"episode_key":"second:1",
            "session_id":"session-1","genres":["Drama"],
            "observation":{"active_ms":900000,"pauses":3,"viewed_cues":5,"uninterrupted_cues":4,
                "known_words":6,"content_words":10,"style_cues":{"polite":2}},
            "voice_actors":[{"id":12,"name":"Sample Actor","dialogue_ms":14400}]}
    });
    let first = episode.clone();
    episode["external_id"] = json!("watch-2");
    episode["occurred_at"] = json!(format!("{date}T03:00:00Z"));
    episode["metadata"]["session_id"] = json!("session-2");
    for data in [
        legacy,
        mined,
        first,
        episode,
        json!({"client":"miiru","kind":"episode_terms","occurred_at":format!("{date}T02:01:00Z"),
            "metadata":{"anime_key":"second","counts":{"進捗":3}}}),
        json!({"client":"miiru","kind":"episode_kanji","occurred_at":format!("{date}T02:01:00Z"),
            "metadata":{"anime_key":"second","counts":{"進":4,"捗":3}}}),
        json!({"client":"miiru","kind":"activity","duration_ms":360000,"occurred_at":format!("{date}T02:10:00Z"),
            "metadata":{"anime_key":"second","local_hour":19}}),
        json!({"client":"miiru","kind":"anki_retention","occurred_at":format!("{date}T04:00:00Z"),
            "metadata":{"anime_key":"second","episode_key":"second:1","remembered":9,"reviews":10}}),
    ] {
        expect(
            api(
                &app,
                Method::POST,
                "/api/v1/telemetry",
                Some(ADMIN),
                Some(data),
            )
            .await,
            StatusCode::CREATED,
        )
        .await;
    }
    for query in [
        "".into(),
        serde_urlencoded::to_string([("q", source)]).unwrap(),
        serde_urlencoded::to_string([("q", "聞かせて")]).unwrap(),
    ] {
        let response = json_body(
            api(
                &app,
                Method::GET,
                &format!("/api/v1/telemetry/mined?{query}"),
                Some(ADMIN),
                None,
            )
            .await,
            StatusCode::OK,
        )
        .await;
        let rows = response["events"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["metadata"]["source_url"], source);
        assert_eq!(rows[0]["later_encounters"], 3);
        assert_eq!(rows[0]["later_titles"], 1);
    }
    let result = json_body(
        api(
            &app,
            Method::GET,
            "/api/v1/telemetry?anime_key=second&session_id=session-2&genre=Drama",
            Some(ADMIN),
            None,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(result["events"].as_array().unwrap().len(), 1);
    let login = web(
        &app,
        Method::POST,
        "/login",
        None,
        Some(ORIGIN),
        "username=admin&password=a+new+admin+password",
        PEER,
    )
    .await;
    let cookie = login.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let page = expect(
        web(
            &app,
            Method::GET,
            "/telemetry/immersion?anime=second&period=month",
            Some(cookie),
            None,
            "",
            PEER,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let page = String::from_utf8(page).unwrap();
    for detail in [
        "80%",
        "Rewatch 1",
        "Sample Actor",
        "90% (9/10 reviews)",
        "Anki review outcomes",
        "data-ak-pie-slice",
        "進",
        "19:00",
    ] {
        assert!(page.contains(detail), "Missing {detail}");
    }
    expect(
        api(
            &app,
            Method::POST,
            "/api/v1/telemetry",
            Some(ADMIN),
            Some(json!({
                "client":"miiru","kind":"anki_retention","occurred_at":format!("{date}T04:00:00Z"),
                "metadata":{"anime_key":"older","anime_title":"Older anime","episode":7,
                    "episode_key":"older:7","remembered":3,"reviews":4}
            })),
        )
        .await,
        StatusCode::CREATED,
    )
    .await;
    let older = expect(
        web(
            &app,
            Method::GET,
            "/telemetry/immersion?anime=older",
            Some(cookie),
            None,
            "",
            PEER,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let older = String::from_utf8(older).unwrap();
    assert!(older.contains("Older anime · Episode 7") && older.contains("75% (3/4 reviews)"));
    let data = expect(
        web(
            &app,
            Method::GET,
            "/data?chart_metric=vocabulary&target=200",
            Some(cookie),
            None,
            "",
            PEER,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let data = String::from_utf8(data).unwrap();
    assert!(data.contains("JLPT study milestones") && data.contains("More history needed"));
    assert!(data.contains(
        r#"<output id="forecast-result" for="forecast-target" class="forecast-result">"#
    ));
    assert!(data.contains(r#"id="event-results" data-ak-log="220" class="ak-log""#));
}

#[sqlx::test(migrations = false)]
#[ignore = "requires DATABASE_URL pointing to a disposable PostgreSQL server"]
async fn private_ingest_and_report_participation(db: PgPool) {
    let app = app(db.clone()).await;
    change(&app, ("admin", RECOVERY), ADMIN.1).await;
    let learner = create(&app, INITIAL.0, INITIAL.1).await;
    change(&app, INITIAL, LEARNER.1).await;
    let owner = learner["id"]
        .as_str()
        .unwrap()
        .parse::<uuid::Uuid>()
        .unwrap();

    let started_at = chrono::Utc::now().to_rfc3339();
    let metric = json!({"metric":"study_time","amount":0.5,"source":"anki",
        "occurred_at":started_at,"external_id":"study"});
    let mined = json!({"client":"miiru","kind":"term_mined","term":"進捗",
        "occurred_at":started_at,"external_id":"mined"});
    let batch = json!([{"type":"metric","data":metric},{"type":"telemetry","data":mined}]);
    for _ in 0..2 {
        let value = json_body(
            api(
                &app,
                Method::POST,
                "/api/v1/ingest",
                Some(LEARNER),
                Some(batch.clone()),
            )
            .await,
            StatusCode::OK,
        )
        .await;
        assert_eq!(value["statuses"], json!([200, 200]));
    }
    let recap = json_body(
        api(
            &app,
            Method::GET,
            "/api/v1/reports/recap?period=week",
            Some(LEARNER),
            None,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(recap["mined"], 1);
    assert_eq!(recap["metrics"][0]["amount"], 0.5);
    let address = "/api/v1/reports/leaderboard?period=year&metric=study_time%3Ahours";
    let hidden = json_body(
        api(&app, Method::GET, address, Some(ADMIN), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(hidden["rows"], json!([]));
    sqlx::query("UPDATE accounts SET leaderboard_opt_in=true WHERE id=$1")
        .bind(owner)
        .execute(&db)
        .await
        .unwrap();
    let public = json_body(
        api(&app, Method::GET, address, Some(ADMIN), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(public["rows"][0]["name"], "learner");
    assert_eq!(public["rows"][0]["amount"], 0.5);

    let login = web(
        &app,
        Method::POST,
        "/login",
        None,
        Some(ORIGIN),
        "username=learner&password=a+new+learner+password",
        PEER,
    )
    .await;
    let cookie = login.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let settings = expect(
        web(
            &app,
            Method::GET,
            "/settings/data",
            Some(cookie),
            None,
            "",
            PEER,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let settings = String::from_utf8(settings).unwrap();
    assert!(settings.contains("Encrypt new logs"));
    assert!(!settings.contains(">Private logs</"));
    assert!(!settings.contains("id=\"private-add\""));
    let credentials_path = "/settings/data/encryption/credentials";
    let salt = STANDARD.encode([16; 16]);
    let enrollment = json!({
        "salt": salt, "nonce": STANDARD.encode([12; 12]), "ciphertext": STANDARD.encode([48; 48]),
        "credential": format!("sk1.{}", "ef".repeat(32)), "current_credential": LEARNER.1,
        "enable": true,
    });
    let enroll = app
        .clone()
        .oneshot(
            request(Method::POST, credentials_path, PEER)
                .header(header::ORIGIN, ORIGIN)
                .header(header::COOKIE, cookie)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(enrollment.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(enroll.status(), StatusCode::OK);
    let password = enrollment["credential"].as_str().unwrap();
    let protected = ("learner", password);
    let cookie = enroll.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    expect(
        api(&app, Method::GET, "/api/v1/me", Some(LEARNER), None).await,
        StatusCode::UNAUTHORIZED,
    )
    .await;
    let mode = json_body(
        api(
            &app,
            Method::GET,
            "/api/v1/credentials?username=learner",
            None,
            None,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(mode["salt"], salt);
    let wrapped = json_body(
        api(
            &app,
            Method::GET,
            "/api/v1/credentials/unlock",
            Some(protected),
            None,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(wrapped["ciphertext"], enrollment["ciphertext"]);
    assert_eq!(wrapped["enabled"], true);
    let encrypted = json!({"version":1, "external_id":"private-test",
        "nonce":STANDARD.encode([11;12]), "ciphertext":STANDARD.encode([19;48])});
    let blocked = json_body(
        api(
            &app,
            Method::POST,
            "/api/v1/ingest",
            Some(protected),
            Some(
                json!([{"type":"metric","data":metric},{"type":"telemetry","data":mined},
            {"type":"private","data":encrypted}]),
            ),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(blocked["statuses"], json!([409, 409, 200]));
    let encrypted_endpoint = "/api/v1/private-logs";
    let other = json_body(
        api(&app, Method::GET, encrypted_endpoint, Some(ADMIN), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(other, json!([]));
    let own = json_body(
        api(&app, Method::GET, encrypted_endpoint, Some(protected), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(own[0]["ciphertext"], encrypted["ciphertext"]);
    let id = own[0]["id"].as_str().unwrap();
    expect(
        api(
            &app,
            Method::DELETE,
            &format!("{encrypted_endpoint}/{id}"),
            Some(ADMIN),
            None,
        )
        .await,
        StatusCode::NOT_FOUND,
    )
    .await;
    expect(
        web(
            &app,
            Method::POST,
            "/settings/data/encryption",
            Some(cookie),
            Some(ORIGIN),
            "",
            PEER,
        )
        .await,
        StatusCode::SEE_OTHER,
    )
    .await;
    let overview = expect(
        web(&app, Method::GET, "/data", Some(cookie), None, "", PEER).await,
        StatusCode::OK,
    )
    .await;
    let overview = String::from_utf8(overview).unwrap();
    assert!(overview.contains("Encrypted entries"));
    assert!(!overview.contains("Encrypt new logs"));
    let after = json_body(
        api(&app, Method::GET, encrypted_endpoint, Some(protected), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(own, after);
    let still_public = json_body(
        api(&app, Method::GET, address, Some(ADMIN), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(public["rows"], still_public["rows"]);
}

#[sqlx::test(migrations = false)]
#[ignore = "requires DATABASE_URL pointing to a disposable PostgreSQL server"]
async fn self_service_deletion_and_atomic_anki_reconciliation(db: PgPool) {
    let app = app(db.clone()).await;
    change(&app, ("admin", RECOVERY), ADMIN.1).await;
    let learner = create(&app, INITIAL.0, INITIAL.1).await;
    let user: uuid::Uuid = learner["id"].as_str().unwrap().parse().unwrap();
    change(&app, INITIAL, LEARNER.1).await;
    let me = |credentials| api(&app, Method::GET, "/api/v1/me", Some(credentials), None);
    let before_reset = json_body(me(LEARNER).await, StatusCode::OK).await;
    assert_eq!(before_reset["learning_data_revision"], 0);

    let create_log =
        |source, amount| json!({"metric":"vocabulary", "source":source, "amount":amount});
    let tracked = json_body(
        api(
            &app,
            Method::POST,
            "/api/v1/logs",
            Some(LEARNER),
            Some(create_log("anki", 50)),
        )
        .await,
        StatusCode::CREATED,
    )
    .await;
    let manual = json_body(
        api(
            &app,
            Method::POST,
            "/api/v1/logs",
            Some(LEARNER),
            Some(create_log("manual", 3)),
        )
        .await,
        StatusCode::CREATED,
    )
    .await;
    expect(
        api(
            &app,
            Method::POST,
            "/api/v1/logs",
            Some(ADMIN),
            Some(create_log("anki", 90)),
        )
        .await,
        StatusCode::CREATED,
    )
    .await;
    let replacement = |amount| {
        json!({
            "remove": [tracked["id"], manual["id"]],
            "events": [{
                "metric":"vocabulary", "source":"anki", "amount":amount, "external_id":"replacement"
            }]
        })
    };
    expect(
        api(
            &app,
            Method::POST,
            "/api/v1/anki/reconcile",
            Some(LEARNER),
            Some(replacement(-5)),
        )
        .await,
        StatusCode::BAD_REQUEST,
    )
    .await;
    let original: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM events WHERE id = $1)")
        .bind(
            tracked["id"]
                .as_str()
                .unwrap()
                .parse::<uuid::Uuid>()
                .unwrap(),
        )
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(original);
    for _ in 0..2 {
        expect(
            api(
                &app,
                Method::POST,
                "/api/v1/anki/reconcile",
                Some(LEARNER),
                Some(replacement(10)),
            )
            .await,
            StatusCode::OK,
        )
        .await;
    }
    let amounts: Vec<rust_decimal::Decimal> =
        sqlx::query_scalar("SELECT amount FROM events WHERE user_id = $1 ORDER BY amount")
            .bind(user)
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(amounts, [3.into(), 10.into()]);

    let login = web(
        &app,
        Method::POST,
        "/login",
        None,
        Some(ORIGIN),
        "username=learner&password=a+new+learner+password",
        PEER,
    )
    .await;
    let cookie = login.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    for path in ["/settings/data/delete", "/settings/data/delete-account"] {
        expect(
            web(
                &app,
                Method::POST,
                path,
                Some(cookie),
                Some(ORIGIN),
                "password=incorrect",
                PEER,
            )
            .await,
            StatusCode::UNAUTHORIZED,
        )
        .await;
    }
    assert_eq!(
        web(
            &app,
            Method::POST,
            "/settings/data/delete",
            Some(cookie),
            Some(ORIGIN),
            "password=a+new+learner+password",
            PEER
        )
        .await
        .headers()[header::LOCATION],
        "/settings/data?data_deleted=true"
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM events")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(count, 1);
    let after_reset = json_body(me(LEARNER).await, StatusCode::OK).await;
    assert_eq!(after_reset["id"], before_reset["id"]);
    assert_eq!(after_reset["learning_data_revision"], 1);
    let admin = json_body(me(ADMIN).await, StatusCode::OK).await;
    assert_eq!(admin["learning_data_revision"], 0);
    expect(
        web(&app, Method::GET, "/entries", Some(cookie), None, "", PEER).await,
        StatusCode::OK,
    )
    .await;
    let deleted = web(
        &app,
        Method::POST,
        "/settings/data/delete-account",
        Some(cookie),
        Some(ORIGIN),
        "password=a+new+learner+password",
        PEER,
    )
    .await;
    assert_eq!(deleted.headers()[header::LOCATION], "/login");
    assert!(
        deleted.headers()[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .contains("Max-Age=0")
    );
    let accounts: i64 = sqlx::query_scalar("SELECT count(*) FROM accounts")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(accounts, 1);
}

#[sqlx::test(migrations = false)]
#[ignore = "requires DATABASE_URL pointing to a disposable PostgreSQL server"]
async fn watch_together_uses_accounts_for_room_operations(db: PgPool) {
    let app = app(db).await;
    let rooms = "/api/v1/watch-together/rooms";

    expect(
        api(
            &app,
            Method::GET,
            "/api/v1/watch-together/health",
            None,
            None,
        )
        .await,
        StatusCode::UNAUTHORIZED,
    )
    .await;
    expect(
        api(&app, Method::GET, rooms, Some(("admin", RECOVERY)), None).await,
        StatusCode::FORBIDDEN,
    )
    .await;
    change(&app, ("admin", RECOVERY), ADMIN.1).await;
    create(&app, INITIAL.0, INITIAL.1).await;
    expect(
        api(&app, Method::GET, rooms, Some(INITIAL), None).await,
        StatusCode::FORBIDDEN,
    )
    .await;
    change(&app, INITIAL, LEARNER.1).await;

    let create_room = json!({
        "host_client_id": "host",
        "host_name": "Host",
        "torrent_title": "Episode",
        "magnet_or_url": "magnet:?xt=urn:btih:episode",
        "info_hash": "episode",
        "file_id": 0,
        "file_name": "episode.mkv",
        "position_sec": 100,
        "is_playing": true,
        "use_pin": true
    });
    let created = json_body(
        api(
            &app,
            Method::POST,
            rooms,
            Some(ADMIN),
            Some(create_room.clone()),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let id = created["room_id"].as_str().unwrap();
    let path = format!("{rooms}/{id}");
    let join = format!("{path}/join");
    let sync = format!("{path}/sync");
    let mined = format!("{path}/mined");
    let rooms_list = json_body(
        api(&app, Method::GET, rooms, Some(LEARNER), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(rooms_list[0]["room_id"], id);
    assert_eq!(rooms_list[0]["has_pin"], true);
    assert!(rooms_list[0].get("pin_code").is_none());

    let mut update = create_room.clone();
    update["room_id"] = json!(id);
    expect(
        api(&app, Method::POST, rooms, Some(LEARNER), Some(update)).await,
        StatusCode::FORBIDDEN,
    )
    .await;
    expect(
        api(&app, Method::DELETE, &path, Some(LEARNER), None).await,
        StatusCode::FORBIDDEN,
    )
    .await;
    expect(
        api(
            &app,
            Method::POST,
            &join,
            Some(LEARNER),
            Some(json!({"client_id": "guest"})),
        )
        .await,
        StatusCode::FORBIDDEN,
    )
    .await;
    let guest_sync =
        json!({"client_id": "guest", "position_sec": 90, "duration_sec": 120, "is_playing": true});
    expect(
        api(
            &app,
            Method::POST,
            &sync,
            Some(LEARNER),
            Some(guest_sync.clone()),
        )
        .await,
        StatusCode::NOT_FOUND,
    )
    .await;
    expect(
        api(
            &app,
            Method::POST,
            &join,
            Some(LEARNER),
            Some(json!({"client_id": "host", "pin_code": created["pin_code"]})),
        )
        .await,
        StatusCode::CONFLICT,
    )
    .await;
    let joined = json_body(
        api(
            &app,
            Method::POST,
            &join,
            Some(LEARNER),
            Some(json!({"client_id": "guest", "pin_code": created["pin_code"]})),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(joined["participant_count"], 2);

    let screenshot = "abcd".repeat(40_000);
    let card = json!({
        "client_id": "host",
        "card": {"word": "日本語", "sentence": "日本語を読む。", "screenshot_base64": screenshot}
    });
    expect(
        api(
            &app,
            Method::POST,
            &mined,
            Some(LEARNER),
            Some(card.clone()),
        )
        .await,
        StatusCode::FORBIDDEN,
    )
    .await;
    let shared = json_body(
        api(&app, Method::POST, &mined, Some(ADMIN), Some(card)).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(shared["card"]["screenshot_base64"], screenshot);
    let small = json!({"client_id": "host", "card": {"word": "次", "sentence": "\"次\""}});
    let second = json_body(
        api(&app, Method::POST, &mined, Some(ADMIN), Some(small)).await,
        StatusCode::OK,
    )
    .await;
    let mut caught_up = guest_sync.clone();
    caught_up["last_event_id"] = second["event_id"].clone();
    let heartbeat = json_body(
        api(&app, Method::POST, &sync, Some(LEARNER), Some(guest_sync)).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(heartbeat["participant_count"], 2);
    assert!(heartbeat["recommended_playback_rate"].as_f64().unwrap() > 1.0);
    assert_eq!(heartbeat["new_mined_events"], json!([shared, second]));
    let heartbeat = json_body(
        api(&app, Method::POST, &sync, Some(LEARNER), Some(caught_up)).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(heartbeat["new_mined_events"], json!([]));

    change(&app, LEARNER, "rotated learner password").await;
    expect(
        api(&app, Method::GET, rooms, Some(LEARNER), None).await,
        StatusCode::UNAUTHORIZED,
    )
    .await;
    let rotated = (LEARNER.0, "rotated learner password");
    expect(
        api(
            &app,
            Method::DELETE,
            &format!("{path}?client_id=host"),
            Some(rotated),
            None,
        )
        .await,
        StatusCode::FORBIDDEN,
    )
    .await;
    expect(
        api(
            &app,
            Method::DELETE,
            &format!("{path}?client_id=guest"),
            Some(rotated),
            None,
        )
        .await,
        StatusCode::NO_CONTENT,
    )
    .await;
    expect(
        api(&app, Method::DELETE, &path, Some(ADMIN), None).await,
        StatusCode::NO_CONTENT,
    )
    .await;
    let health = json_body(
        api(
            &app,
            Method::GET,
            "/api/v1/watch-together/health",
            Some(ADMIN),
            None,
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(health["active_rooms"], 0);
}
