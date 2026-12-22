use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
};
use chrono::Utc;
use service_compass_backend::{app, config::Config, db, state::AppState};
use tower::ServiceExt;

async fn test_state() -> AppState {
    let config = Arc::new(Config {
        bind: "127.0.0.1:0".into(),
        database_url: "sqlite::memory:".into(),
        secret_key: Some("test-secret".into()),
        secret_file: Path::new("target/test-secret.key").into(),
        static_dir: Path::new("missing").into(),
        log_dir: Path::new("target/test-logs").into(),
        webauthn_origin: Some("http://localhost:3000".into()),
        webauthn_rp_id: None,
        production: false,
    });
    AppState::new(db::test_pool().await, config).unwrap()
}

async fn test_app() -> axum::Router {
    app(test_state().await, Path::new("missing"))
}

async fn login_token(app: &axum::Router) -> String {
    let login = app
        .clone()
        .oneshot(
            Request::post("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"username":"admin","password":"admin"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login.status(), StatusCode::OK);
    let body = to_bytes(login.into_body(), 1024).await.unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    payload["token"].as_str().unwrap().to_owned()
}

async fn login_cookie(app: &axum::Router) -> String {
    let login = app
        .clone()
        .oneshot(
            Request::post("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"username":"admin","password":"admin"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login.status(), StatusCode::OK);
    login
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned()
}

async fn webhook_counter() -> (String, Arc<AtomicUsize>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let count = Arc::new(AtomicUsize::new(0));
    let handler_count = Arc::clone(&count);
    let router = axum::Router::new().route(
        "/",
        axum::routing::post(move || {
            let count = Arc::clone(&handler_count);
            async move {
                count.fetch_add(1, Ordering::SeqCst);
                StatusCode::OK
            }
        }),
    );
    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    (format!("http://{address}/"), count)
}

async fn wait_for_webhook_count(count: &AtomicUsize, expected: usize) {
    for _ in 0..50 {
        if count.load(Ordering::SeqCst) >= expected {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("等待聚合 Webhook 超时");
}

#[tokio::test]
async fn health_is_public() {
    let response = test_app()
        .await
        .oneshot(Request::get("/api/health").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn groups_require_a_session() {
    let response = test_app()
        .await
        .oneshot(Request::get("/api/groups").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn login_creates_an_accepted_session() {
    let app = test_app().await;
    let token = login_token(&app).await;

    let response = app
        .oneshot(
            Request::get("/api/groups")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn passkey_status_is_public_and_has_no_credentials_initially() {
    let response = test_app()
        .await
        .oneshot(
            Request::get("/api/auth/passkeys/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = to_bytes(response.into_body(), 1024).await.unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(payload["enabled"], true);
    assert_eq!(payload["available"], false);
}

#[tokio::test]
async fn passkey_registration_requires_login() {
    let response = test_app()
        .await
        .oneshot(
            Request::post("/api/auth/passkeys/registration/start")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"name":"Windows Hello"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn logged_in_admin_can_start_passkey_registration() {
    let app = test_app().await;
    let token = login_token(&app).await;
    let response = app
        .oneshot(
            Request::post("/api/auth/passkeys/registration/start")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"name":"Windows Hello"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = to_bytes(response.into_body(), 4096).await.unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert!(payload["challenge_id"].as_str().is_some());
    assert!(
        payload["options"]["publicKey"]["challenge"]
            .as_str()
            .is_some()
    );
    assert_eq!(
        payload["options"]["publicKey"]["rp"]["name"],
        "ServiceCompass"
    );
}

#[tokio::test]
async fn public_content_requires_login_outside_anonymous_networks() {
    let response = test_app()
        .await
        .oneshot(
            Request::get("/api/dashboard")
                .header("x-forwarded-for", "8.8.8.8")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn logged_in_external_client_can_read_public_content() {
    let app = test_app().await;
    let token = login_token(&app).await;

    let response = app
        .oneshot(
            Request::get("/api/dashboard")
                .header("x-forwarded-for", "8.8.8.8")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn session_cookie_can_read_public_content_from_external_client() {
    let app = test_app().await;
    let cookie = login_cookie(&app).await;

    let response = app
        .oneshot(
            Request::get("/api/dashboard")
                .header("x-forwarded-for", "8.8.8.8")
                .header(header::COOKIE, cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn settings_reject_invalid_anonymous_networks() {
    let app = test_app().await;
    let token = login_token(&app).await;

    let response = app
        .oneshot(
            Request::put("/api/settings")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"retention_days":30,"log_retention_days":30,"cert_expiry_warning_days":30,"notification_cooldown_sec":300,"dashboard_refresh_interval_sec":30,"anonymous_access_cidrs":"192.168.1.0/33"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn settings_include_notification_noise_controls() {
    let app = test_app().await;
    let token = login_token(&app).await;

    let response = app
        .oneshot(
            Request::get("/api/settings")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = to_bytes(response.into_body(), 4096).await.unwrap();
    let settings: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(settings["notification_failure_threshold"], 2);
    assert_eq!(settings["notification_group_burst_limit"], 3);
    assert_eq!(settings["notification_group_burst_window_sec"], 120);
    assert_eq!(settings["notification_http_aggregation_window_sec"], 120);
    assert_eq!(settings["notification_http_aggregation_threshold"], 2);
}

#[tokio::test]
async fn http_notifications_are_aggregated_for_down_and_recovery() {
    let state = test_state().await;
    let (webhook_url, webhook_count) = webhook_counter().await;
    let config = state
        .secrets
        .encrypt(&serde_json::json!({ "url": webhook_url }).to_string())
        .unwrap();
    sqlx::query(
        "INSERT INTO notification_channels \
         (id, name, channel_type, enabled, config_secret, created_at, updated_at) \
         VALUES ('aggregate-channel', '聚合测试', 'webhook', 1, ?, 'now', 'now')",
    )
    .bind(config)
    .execute(&state.pool)
    .await
    .unwrap();
    for suffix in ["a", "b", "c"] {
        let service_id = format!("aggregate-service-{suffix}");
        let monitor_id = format!("aggregate-monitor-{suffix}");
        sqlx::query(
            "INSERT INTO services (id, group_id, name, created_at, updated_at) \
             VALUES (?, '00000000-0000-0000-0000-000000000000', ?, 'now', 'now')",
        )
        .bind(&service_id)
        .bind(format!("聚合服务 {suffix}"))
        .execute(&state.pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO monitors (id, service_id, name, monitor_type, target_url, created_at, updated_at) \
             VALUES (?, ?, ?, 'http', 'https://example.com', 'now', 'now')",
        )
        .bind(&monitor_id)
        .bind(&service_id)
        .bind(format!("聚合监控 {suffix}"))
        .execute(&state.pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO monitor_states \
             (monitor_id, current_status, previous_status, consecutive_failures, last_checked_at, \
              last_error, updated_at) VALUES (?, 'down', 'up', 2, 'now', '连接失败', 'now')",
        )
        .bind(&monitor_id)
        .execute(&state.pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO notification_rules \
             (id, monitor_id, channel_id, enabled, created_at, updated_at) \
             VALUES (?, ?, 'aggregate-channel', 1, 'now', 'now')",
        )
        .bind(format!("aggregate-rule-{suffix}"))
        .bind(&monitor_id)
        .execute(&state.pool)
        .await
        .unwrap();
        service_compass_backend::notify::aggregation::enqueue(
            &state,
            &monitor_id,
            "aggregate-channel",
            "monitor_down",
            1,
        )
        .await;
    }

    service_compass_backend::notify::aggregation::start(state.clone());
    wait_for_webhook_count(&webhook_count, 1).await;
    let down_deliveries: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM notification_deliveries WHERE event_type = 'monitor_down' AND success = 1",
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    let open_events: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM notification_open_events")
        .fetch_one(&state.pool)
        .await
        .unwrap();
    assert_eq!(down_deliveries, 1);
    assert_eq!(open_events, 3);

    sqlx::query(
        "UPDATE monitor_states SET current_status = 'up', previous_status = 'down', \
         consecutive_failures = 0, last_error = NULL, updated_at = 'now' \
         WHERE monitor_id IN ('aggregate-monitor-a', 'aggregate-monitor-b')",
    )
    .execute(&state.pool)
    .await
    .unwrap();
    for suffix in ["a", "b"] {
        service_compass_backend::notify::aggregation::enqueue(
            &state,
            &format!("aggregate-monitor-{suffix}"),
            "aggregate-channel",
            "monitor_recovery",
            1,
        )
        .await;
    }
    tokio::time::sleep(std::time::Duration::from_secs(4)).await;
    assert_eq!(webhook_count.load(Ordering::SeqCst), 1);
    let open_events: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM notification_open_events")
        .fetch_one(&state.pool)
        .await
        .unwrap();
    assert_eq!(open_events, 3);

    sqlx::query(
        "UPDATE monitor_states SET current_status = 'up', previous_status = 'down', \
         consecutive_failures = 0, last_error = NULL, updated_at = 'now' \
         WHERE monitor_id = 'aggregate-monitor-c'",
    )
    .execute(&state.pool)
    .await
    .unwrap();
    service_compass_backend::notify::aggregation::enqueue(
        &state,
        "aggregate-monitor-c",
        "aggregate-channel",
        "monitor_recovery",
        1,
    )
    .await;
    wait_for_webhook_count(&webhook_count, 2).await;
    let recovery_deliveries: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM notification_deliveries WHERE event_type = 'monitor_recovery' AND success = 1",
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    let open_events: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM notification_open_events")
        .fetch_one(&state.pool)
        .await
        .unwrap();
    assert_eq!(recovery_deliveries, 1);
    assert_eq!(open_events, 0);

    sqlx::query(
        "UPDATE monitor_states SET current_status = 'down', previous_status = 'up', \
         consecutive_failures = 2, last_error = '单服务故障', updated_at = 'now' \
         WHERE monitor_id = 'aggregate-monitor-a'",
    )
    .execute(&state.pool)
    .await
    .unwrap();
    service_compass_backend::notify::aggregation::enqueue(
        &state,
        "aggregate-monitor-a",
        "aggregate-channel",
        "monitor_down",
        1,
    )
    .await;
    wait_for_webhook_count(&webhook_count, 3).await;
    let down_deliveries: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM notification_deliveries WHERE event_type = 'monitor_down' AND success = 1",
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert_eq!(down_deliveries, 2);

    service_compass_backend::notify::aggregation::enqueue(
        &state,
        "aggregate-monitor-b",
        "aggregate-channel",
        "monitor_down",
        60,
    )
    .await;
    service_compass_backend::notify::aggregation::cancel_opposite(
        &state,
        "aggregate-monitor-b",
        "monitor_recovery",
    )
    .await;
    let pending: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM notification_pending_events WHERE monitor_id = 'aggregate-monitor-b'",
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert_eq!(pending, 0);
}

#[tokio::test]
async fn settings_cleanup_caps_monitor_checks_per_monitor() {
    let state = test_state().await;
    let app = app(state.clone(), Path::new("missing"));
    let token = login_token(&app).await;

    let created = app
        .clone()
        .oneshot(
            Request::post("/api/monitors")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"service_id":null,"name":"Cleanup Target","monitor_type":"http","target_url":"https://example.com","target_url_mode":"custom","enabled":true}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::OK);
    let body = to_bytes(created.into_body(), 4096).await.unwrap();
    let monitor: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let monitor_id = monitor["id"].as_str().unwrap();

    for index in 0..105 {
        sqlx::query(
            "INSERT INTO monitor_checks (id, monitor_id, status, checked_at) VALUES (?, ?, 'up', ?)",
        )
        .bind(format!("check-{index:03}"))
        .bind(monitor_id)
        .bind(format!("2026-07-02T00:{index:02}:00Z"))
        .execute(&state.pool)
        .await
        .unwrap();
    }

    let response = app
        .clone()
        .oneshot(
            Request::put("/api/settings")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"retention_days":365,"log_retention_days":30,"monitor_checks_max_per_monitor":100,"cert_expiry_warning_days":30,"notification_cooldown_sec":300,"dashboard_refresh_interval_sec":30,"anonymous_access_cidrs":"127.0.0.1/8"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM monitor_checks WHERE monitor_id = ?")
        .bind(monitor_id)
        .fetch_one(&state.pool)
        .await
        .unwrap();
    assert_eq!(count, 100);
}

#[tokio::test]
async fn monitor_checks_update_daily_health_stats_transactionally() {
    let state = test_state().await;
    sqlx::query(
        "INSERT INTO services (id, group_id, name, created_at, updated_at) \
         VALUES ('health-persist-service', '00000000-0000-0000-0000-000000000000', \
         '健康写入服务', 'now', 'now')",
    )
    .execute(&state.pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO monitors (id, service_id, name, monitor_type, interval_sec, created_at, updated_at) \
         VALUES ('health-persist-monitor', 'health-persist-service', '健康写入监控', 'http', 60, 'now', 'now')",
    )
    .execute(&state.pool)
    .await
    .unwrap();
    let monitor = sqlx::query_as::<_, service_compass_backend::models::monitor::MonitorRow>(
        "SELECT * FROM monitors WHERE id = 'health-persist-monitor'",
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();

    for (status, latency_ms) in [
        ("up", Some(20)),
        ("down", None),
        ("down", None),
        ("up", Some(40)),
    ] {
        service_compass_backend::monitor::status::persist(
            &state,
            &monitor,
            &service_compass_backend::monitor::CheckResult {
                status: status.into(),
                latency_ms,
                status_code: None,
                error_message: (status == "down").then(|| "连接失败".into()),
                extra_json: None,
                internal_error: false,
            },
        )
        .await
        .unwrap();
    }

    let stats: (i64, i64, i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT check_count, up_count, down_count, incident_count, \
         estimated_downtime_seconds, latency_sum_ms, latency_count \
         FROM monitor_daily_health_stats WHERE monitor_id = 'health-persist-monitor'",
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert_eq!(stats, (4, 2, 2, 1, 120, 60, 2));

    let raw_checks: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM monitor_checks WHERE monitor_id = 'health-persist-monitor'",
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert_eq!(raw_checks, 4);
}

#[tokio::test]
async fn health_statistics_support_ranges_hierarchy_and_filters() {
    let state = test_state().await;
    for (space_id, space_name) in [("health-space-a", "家庭"), ("health-space-b", "云端")] {
        sqlx::query(
            "INSERT INTO spaces (id, name, sort_order, created_at, updated_at) \
             VALUES (?, ?, 1, 'now', 'now')",
        )
        .bind(space_id)
        .bind(space_name)
        .execute(&state.pool)
        .await
        .unwrap();
    }
    for (group_id, space_id, group_name) in [
        ("health-group-a", "health-space-a", "家庭服务"),
        ("health-group-b", "health-space-b", "云端服务"),
    ] {
        sqlx::query(
            "INSERT INTO groups (id, space_id, name, sort_order, created_at, updated_at) \
             VALUES (?, ?, ?, 1, 'now', 'now')",
        )
        .bind(group_id)
        .bind(space_id)
        .bind(group_name)
        .execute(&state.pool)
        .await
        .unwrap();
    }
    for (suffix, group_id, status) in [
        ("a", "health-group-a", "down"),
        ("b", "health-group-b", "up"),
    ] {
        let service_id = format!("health-service-{suffix}");
        let monitor_id = format!("health-monitor-{suffix}");
        sqlx::query(
            "INSERT INTO services (id, group_id, name, created_at, updated_at) \
             VALUES (?, ?, ?, 'now', 'now')",
        )
        .bind(&service_id)
        .bind(group_id)
        .bind(format!("健康服务 {suffix}"))
        .execute(&state.pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO monitors (id, service_id, name, monitor_type, interval_sec, created_at, updated_at) \
             VALUES (?, ?, ?, 'http', 60, 'now', 'now')",
        )
        .bind(&monitor_id)
        .bind(&service_id)
        .bind(format!("健康监控 {suffix}"))
        .execute(&state.pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO monitor_states (monitor_id, current_status, consecutive_failures, updated_at) \
             VALUES (?, ?, 0, 'now')",
        )
        .bind(&monitor_id)
        .bind(status)
        .execute(&state.pool)
        .await
        .unwrap();
    }

    let today = Utc::now().date_naive().to_string();
    for (monitor_id, up_count, down_count, incident_count, downtime, latency_sum) in [
        (
            "health-monitor-a",
            90_i64,
            10_i64,
            2_i64,
            600_i64,
            9_000_i64,
        ),
        ("health-monitor-b", 100, 0, 0, 0, 5_000),
    ] {
        sqlx::query(
            "INSERT INTO monitor_daily_health_stats \
             (monitor_id, stat_date, check_count, up_count, down_count, incident_count, \
              estimated_downtime_seconds, latency_sum_ms, latency_count, updated_at) \
             VALUES (?, ?, 100, ?, ?, ?, ?, ?, 100, 'now')",
        )
        .bind(monitor_id)
        .bind(&today)
        .bind(up_count)
        .bind(down_count)
        .bind(incident_count)
        .bind(downtime)
        .bind(latency_sum)
        .execute(&state.pool)
        .await
        .unwrap();
    }

    let app = app(state, Path::new("missing"));
    let token = login_token(&app).await;
    let response = app
        .clone()
        .oneshot(
            Request::get("/api/health-statistics?range=365d")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = to_bytes(response.into_body(), 128 * 1024).await.unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(payload["range_days"], 365);
    assert_eq!(payload["summary"]["service_count"], 2);
    assert_eq!(payload["summary"]["online_service_count"], 1);
    assert_eq!(payload["summary"]["down_service_count"], 1);
    assert_eq!(payload["summary"]["availability_percent"], 95.0);
    assert_eq!(payload["summary"]["fault_rate_percent"], 5.0);
    assert_eq!(payload["summary"]["incident_count"], 2);
    assert_eq!(payload["spaces"].as_array().unwrap().len(), 2);
    assert_eq!(
        payload["spaces"][0]["groups"][0]["services"][0]["daily"]
            .as_array()
            .unwrap()
            .len(),
        365
    );

    let filtered = app
        .clone()
        .oneshot(
            Request::get(
                "/api/health-statistics?range=15d&space_id=health-space-a&group_id=health-group-a",
            )
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(filtered.status(), StatusCode::OK);
    let body = to_bytes(filtered.into_body(), 32 * 1024).await.unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(payload["summary"]["service_count"], 1);
    assert_eq!(payload["summary"]["availability_percent"], 90.0);
    assert_eq!(payload["spaces"][0]["name"], "家庭");
    assert_eq!(payload["spaces"][0]["groups"][0]["name"], "家庭服务");

    let invalid = app
        .oneshot(
            Request::get("/api/health-statistics?range=90d")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(invalid.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn service_can_be_created_without_group_and_with_monitor() {
    let app = test_app().await;
    let token = login_token(&app).await;

    let response = app
        .clone()
        .oneshot(
            Request::post("/api/services")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"group_id":null,"name":"No Group","public_url":"https://example.com","docker_endpoint_id":"endpoint-1","docker_container_id":"container-1","create_monitor":true,"monitor":{"name":"Keyword","monitor_type":"http_keyword","target_url_mode":"public","keyword":"Example Domain"}}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let monitors = app
        .clone()
        .oneshot(
            Request::get("/api/monitors")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let body = to_bytes(monitors.into_body(), 4096).await.unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let monitors = payload.as_array().unwrap();
    assert_eq!(monitors.len(), 2);
    assert!(
        monitors
            .iter()
            .any(|item| item["monitor_type"] == "http_keyword")
    );
    assert!(monitors.iter().any(|item| item["monitor_type"] == "docker"));

    let dashboard = app
        .oneshot(Request::get("/api/dashboard").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(dashboard.status(), StatusCode::OK);
    let body = to_bytes(dashboard.into_body(), 16_384).await.unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert!(payload.get("groups").is_none());
    let tracks = &payload["spaces"][0]["groups"][0]["services"][0]["monitor_tracks"];
    assert_eq!(tracks.as_array().map(Vec::len), Some(2));
}

#[tokio::test]
async fn service_can_be_created_without_urls() {
    let app = test_app().await;
    let token = login_token(&app).await;

    let response = app
        .oneshot(
            Request::post("/api/services")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"group_id":null,"name":"Only Display","icon_type":"initial","enabled":true,"sort_order":0,"create_monitor":false,"cert_expiry_notify":false}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = to_bytes(response.into_body(), 4096).await.unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert!(payload["public_url"].is_null());
    assert!(payload["local_url"].is_null());
    assert!(payload.get("preferred_url_mode").is_none());
}

#[tokio::test]
async fn service_urls_must_be_unique_within_the_same_group() {
    let state = test_state().await;
    for group_id in ["duplicate-group", "other-group"] {
        sqlx::query(
            "INSERT INTO groups (id, space_id, name, sort_order, created_at, updated_at) \
             VALUES (?, '00000000-0000-0000-0000-000000000001', ?, 1, 'now', 'now')",
        )
        .bind(group_id)
        .bind(group_id)
        .execute(&state.pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO services (id, group_id, name, public_url, created_at, updated_at) \
         VALUES ('existing-service', 'duplicate-group', '已有服务', 'https://example.com', 'now', 'now')",
    )
    .execute(&state.pool)
    .await
    .unwrap();

    let app = app(state, Path::new("missing"));
    let token = login_token(&app).await;
    let duplicate = app
        .clone()
        .oneshot(
            Request::post("/api/services")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"group_id":"duplicate-group","name":"重复服务","local_url":"https://EXAMPLE.com/","icon_type":"initial","create_monitor":false}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(duplicate.status(), StatusCode::BAD_REQUEST);
    let body = to_bytes(duplicate.into_body(), 4096).await.unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        payload["error"]["message"],
        "内网地址与同一空间和分组内的服务「已有服务」的外网地址重复"
    );

    let other_group = app
        .clone()
        .oneshot(
            Request::post("/api/services")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"group_id":"other-group","name":"其他分组服务","local_url":"https://example.com/","icon_type":"initial","create_monitor":false}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(other_group.status(), StatusCode::OK);

    let update_self = app
        .oneshot(
            Request::put("/api/services/existing-service")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"group_id":"duplicate-group","name":"已有服务","public_url":"https://example.com/","icon_type":"initial","create_monitor":false}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(update_self.status(), StatusCode::OK);
}

#[tokio::test]
async fn service_open_url_can_include_basic_auth_for_authenticated_click() {
    let app = test_app().await;
    let token = login_token(&app).await;

    let created = app
        .clone()
        .oneshot(
            Request::post("/api/services")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"group_id":null,"name":"Protected","local_url":"http://10.0.0.175:9091","public_url":"https://example.com/admin","create_monitor":true,"monitor":{"name":"","monitor_type":"http","target_url_mode":"public","auth_type":"basic","auth_username":"alice","auth_password":"secret"}}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::OK);
    let body = to_bytes(created.into_body(), 4096).await.unwrap();
    let service: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let service_id = service["id"].as_str().unwrap();

    let opened = app
        .clone()
        .oneshot(
            Request::post(format!("/api/services/{service_id}/test-open?mode=public"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(opened.status(), StatusCode::OK);
    let body = to_bytes(opened.into_body(), 4096).await.unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(payload["url"], "https://alice:secret@example.com/admin");

    let opened = app
        .oneshot(
            Request::post(format!("/api/services/{service_id}/test-open?mode=local"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(opened.status(), StatusCode::OK);
    let body = to_bytes(opened.into_body(), 4096).await.unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(payload["url"], "http://alice:secret@10.0.0.175:9091/");
}

#[tokio::test]
async fn postgres_monitor_can_be_created_with_secret_password() {
    let app = test_app().await;
    let token = login_token(&app).await;

    let response = app
        .oneshot(
            Request::post("/api/monitors")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"service_id":null,"name":"PostgreSQL","monitor_type":"postgres","target_url":"127.0.0.1","target_url_mode":"custom","domain":"postgres","auth_username":"postgres","auth_password":"secret","expected_value":"SELECT 1","cert_port":5432,"enabled":true}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = to_bytes(response.into_body(), 4096).await.unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(payload["monitor_type"], "postgres");
    assert_eq!(payload["has_auth_password"], true);
    assert!(payload.get("auth_password").is_none());
}

#[tokio::test]
async fn postgres_monitor_rejects_write_sql() {
    let app = test_app().await;
    let token = login_token(&app).await;

    let response = app
        .oneshot(
            Request::post("/api/monitors")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"service_id":null,"name":"PostgreSQL","monitor_type":"postgres","target_url":"127.0.0.1","target_url_mode":"custom","domain":"postgres","auth_username":"postgres","expected_value":"DELETE FROM users","cert_port":5432,"enabled":true}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn notification_channel_with_bad_secret_does_not_break_list() {
    let state = test_state().await;
    sqlx::query(
        "INSERT INTO notification_channels (id, name, channel_type, enabled, config_secret, created_at, updated_at) \
         VALUES ('bad-channel', 'Bad Channel', 'webhook', true, 'old-or-broken-secret', 'now', 'now')",
    )
    .execute(&state.pool)
    .await
    .unwrap();
    let app = app(state, Path::new("missing"));
    let token = login_token(&app).await;

    let response = app
        .oneshot(
            Request::get("/api/notifications/channels")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = to_bytes(response.into_body(), 4096).await.unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(payload[0]["configured"], false);
    assert_eq!(payload[0]["config"], serde_json::json!({}));
}

#[tokio::test]
async fn services_can_be_updated_in_batch() {
    let state = test_state().await;
    sqlx::query(
        "INSERT INTO groups (id, space_id, name, sort_order, created_at, updated_at) \
         VALUES ('batch-group', '00000000-0000-0000-0000-000000000001', '批量分组', 1, 'now', 'now')",
    )
    .execute(&state.pool)
    .await
    .unwrap();
    for service_id in ["batch-service-a", "batch-service-b"] {
        sqlx::query(
            "INSERT INTO services (id, group_id, name, created_at, updated_at) \
             VALUES (?, '00000000-0000-0000-0000-000000000000', ?, 'now', 'now')",
        )
        .bind(service_id)
        .bind(service_id)
        .execute(&state.pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO monitors (id, service_id, name, monitor_type, created_at, updated_at) \
         VALUES ('batch-monitor', 'batch-service-a', '批量监控', 'http', 'now', 'now')",
    )
    .execute(&state.pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO notification_channels (id, name, channel_type, enabled, config_secret, created_at, updated_at) \
         VALUES ('batch-channel', '批量通道', 'webhook', true, 'secret', 'now', 'now')",
    )
    .execute(&state.pool)
    .await
    .unwrap();

    let app = app(state.clone(), Path::new("missing"));
    let token = login_token(&app).await;
    let response = app
        .oneshot(
            Request::post("/api/services/batch")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"ids":["batch-service-a","batch-service-b"],"group_id":"batch-group","enabled":false,"status_notify_enabled":true,"status_notification_channel_ids":["batch-channel"]}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let updated: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM services WHERE group_id = 'batch-group' AND enabled = 0",
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    let rules: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM notification_rules \
         WHERE monitor_id = 'batch-monitor' AND channel_id = 'batch-channel' AND enabled = 1",
    )
    .fetch_one(&state.pool)
    .await
    .unwrap();
    assert_eq!(updated, 2);
    assert_eq!(rules, 1);
}


#[tokio::test]
async fn local_mode_requires_local_url_and_probes_exact_local_target() {
    async fn ok_server() -> (String, Arc<AtomicUsize>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&hits);
        let router = axum::Router::new().route(
            "/",
            axum::routing::get(move || {
                let counter = Arc::clone(&counter);
                async move {
                    counter.fetch_add(1, Ordering::SeqCst);
                    (StatusCode::OK, "ok")
                }
            }),
        );
        tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        (format!("http://{address}/"), hits)
    }

    let (local_url, local_hits) = ok_server().await;
    let (public_url, public_hits) = ok_server().await;
    let state = test_state().await;
    let app = app(state.clone(), Path::new("missing"));
    let token = login_token(&app).await;

    // 选择内网地址但未填 local_url（即使有 public_url）应拒绝保存。
    let missing_local = app
        .clone()
        .oneshot(
            Request::post("/api/services")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "group_id": null,
                        "name": "Missing Local",
                        "public_url": public_url,
                        "create_monitor": true,
                        "monitor": {
                            "name": "Local Only",
                            "monitor_type": "http",
                            "target_url_mode": "local"
                        }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_local.status(), StatusCode::BAD_REQUEST);

    // 填写 local_url 后创建，监控应只访问 local_url 并返回 resolved_target_url。
    let created = app
        .clone()
        .oneshot(
            Request::post("/api/services")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "group_id": null,
                        "name": "Local Service",
                        "local_url": local_url,
                        "public_url": public_url,
                        "create_monitor": true,
                        "monitor": {
                            "name": "Local Monitor",
                            "monitor_type": "http",
                            "target_url_mode": "local",
                            "target_url": "https://stale.example.com"
                        }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::OK);
    let body = to_bytes(created.into_body(), 4096).await.unwrap();
    let service: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let service_id = service["id"].as_str().unwrap().to_owned();

    let list = app
        .clone()
        .oneshot(
            Request::get("/api/monitors")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(list.status(), StatusCode::OK);
    let body = to_bytes(list.into_body(), 8192).await.unwrap();
    let monitors: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let monitor = &monitors[0];
    let monitor_id = monitor["id"].as_str().unwrap().to_owned();
    assert_eq!(monitor["target_url_mode"], "local");
    assert!(monitor["target_url"].is_null());
    assert_eq!(monitor["resolved_target_url"], local_url);

    let test_resp = app
        .clone()
        .oneshot(
            Request::post(format!("/api/monitors/{monitor_id}/test"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(test_resp.status(), StatusCode::OK);
    let body = to_bytes(test_resp.into_body(), 4096).await.unwrap();
    let result: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(result["status"], "up");
    assert_eq!(local_hits.load(Ordering::SeqCst), 1);
    assert_eq!(public_hits.load(Ordering::SeqCst), 0);

    // 模拟下一次检查在未来，更新监控后应立即重置 next_check_at。
    let future = (Utc::now() + chrono::Duration::hours(1)).to_rfc3339();
    sqlx::query("UPDATE monitor_states SET next_check_at = ? WHERE monitor_id = ?")
        .bind(&future)
        .bind(&monitor_id)
        .execute(&state.pool)
        .await
        .unwrap();

    let updated = app
        .oneshot(
            Request::put(format!("/api/monitors/{monitor_id}"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "service_id": service_id,
                        "name": "Local Monitor Updated",
                        "monitor_type": "http",
                        "target_url_mode": "local",
                        "target_url": "https://stale-again.example.com"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(updated.status(), StatusCode::OK);
    let body = to_bytes(updated.into_body(), 4096).await.unwrap();
    let updated_monitor: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert!(updated_monitor["target_url"].is_null());
    let next_check_at: String =
        sqlx::query_scalar("SELECT next_check_at FROM monitor_states WHERE monitor_id = ?")
            .bind(&monitor_id)
            .fetch_one(&state.pool)
            .await
            .unwrap();
    assert!(next_check_at < future);
}

#[tokio::test]
async fn notification_channel_redacts_secrets_and_preserves_blank_updates() {
    let state = test_state().await;
    let app = app(state.clone(), Path::new("missing"));
    let token = login_token(&app).await;

    let created = app
        .clone()
        .oneshot(
            Request::post("/api/notifications/channels")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "name": "Bark Test",
                        "channel_type": "bark",
                        "enabled": true,
                        "config": {
                            "server_url": "https://api.day.app",
                            "device_key": "top-secret-device-key"
                        }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::OK);
    let body = to_bytes(created.into_body(), 4096).await.unwrap();
    let channel: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let channel_id = channel["id"].as_str().unwrap().to_owned();
    assert!(channel["config"].get("device_key").is_none());
    assert_eq!(channel["config"]["has_device_key"], true);

    let updated = app
        .oneshot(
            Request::put(format!("/api/notifications/channels/{channel_id}"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "name": "Bark Updated",
                        "channel_type": "bark",
                        "enabled": true,
                        "config": {
                            "server_url": "https://bark.example.com",
                            "device_key": ""
                        }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(updated.status(), StatusCode::OK);
    let secret: String =
        sqlx::query_scalar("SELECT config_secret FROM notification_channels WHERE id = ?")
            .bind(&channel_id)
            .fetch_one(&state.pool)
            .await
            .unwrap();
    let decrypted: serde_json::Value =
        serde_json::from_str(&state.secrets.decrypt(&secret).unwrap()).unwrap();
    assert_eq!(decrypted["device_key"], "top-secret-device-key");
    assert_eq!(decrypted["server_url"], "https://bark.example.com");
}
