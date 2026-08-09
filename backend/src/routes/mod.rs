pub mod dashboard;
pub mod docker;
pub mod groups;
pub mod health_statistics;
pub mod icons;
pub mod logs;
pub mod maintenance;
pub mod monitors;
pub mod notifications;
pub mod services;
pub mod services_batch;
pub mod settings;
pub mod version;

use axum::{Json, Router, routing::get};

use crate::{auth, passkey, state::AppState, time};

pub fn public() -> Router<AppState> {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/auth/login", axum::routing::post(auth::login))
        .route("/api/auth/passkeys/status", get(passkey::status))
        .route(
            "/api/auth/passkeys/authentication/start",
            axum::routing::post(passkey::start_authentication),
        )
        .route(
            "/api/auth/passkeys/authentication/finish",
            axum::routing::post(passkey::finish_authentication),
        )
}

pub fn public_content() -> Router<AppState> {
    Router::new()
        .merge(dashboard::router())
        .merge(icons::public_router())
}

pub fn protected() -> Router<AppState> {
    Router::new()
        .route(
            "/api/auth/me",
            get(auth::me).delete(auth::logout).post(auth::logout),
        )
        .route("/api/auth/logout", axum::routing::post(auth::logout))
        .route(
            "/api/auth/credentials",
            axum::routing::put(auth::update_credentials),
        )
        .route("/api/auth/passkeys", get(passkey::list_credentials))
        .route(
            "/api/auth/passkeys/{id}",
            axum::routing::delete(passkey::delete_credential),
        )
        .route(
            "/api/auth/passkeys/registration/start",
            axum::routing::post(passkey::start_registration),
        )
        .route(
            "/api/auth/passkeys/registration/finish",
            axum::routing::post(passkey::finish_registration),
        )
        .merge(groups::router())
        .merge(health_statistics::router())
        .merge(icons::router())
        .merge(logs::router())
        .merge(maintenance::router())
        .merge(docker::router())
        .merge(monitors::router())
        .merge(notifications::router())
        .merge(services::router())
        .merge(services_batch::router())
        .merge(settings::router())
        .merge(version::router())
}

async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "status": "ok",
        "app": "ServiceCompass",
        "version": version::current_version(),
        "timezone": time::configured_timezone()
    }))
}
