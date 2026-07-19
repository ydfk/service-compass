use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use anyhow::{Context, bail};
use axum::{
    Json,
    extract::{Path, State},
    http::header::SET_COOKIE,
    response::IntoResponse,
};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use uuid::Uuid;
use webauthn_rs::{
    Webauthn, WebauthnBuilder,
    prelude::{
        CreationChallengeResponse, Passkey, PasskeyAuthentication, PasskeyRegistration,
        PublicKeyCredential, RegisterPublicKeyCredential, RequestChallengeResponse, Url,
    },
};

use crate::{
    auth::{create_session, session_cookie},
    config::Config,
    error::{AppError, AppResult},
    state::AppState,
};

const CHALLENGE_TTL: Duration = Duration::from_secs(5 * 60);
const MAX_PENDING_CHALLENGES: usize = 128;

pub struct PasskeyService {
    webauthn: Option<Webauthn>,
    origin: Option<String>,
    rp_id: Option<String>,
    registration_challenges: Mutex<HashMap<String, PendingRegistration>>,
    authentication_challenges: Mutex<HashMap<String, PendingAuthentication>>,
}

struct PendingRegistration {
    state: PasskeyRegistration,
    name: String,
    created_at: Instant,
}

struct PendingAuthentication {
    state: PasskeyAuthentication,
    created_at: Instant,
}

#[derive(Serialize)]
pub struct PasskeyStatus {
    enabled: bool,
    available: bool,
}

#[derive(Serialize)]
pub struct PasskeyOverview {
    enabled: bool,
    origin: Option<String>,
    rp_id: Option<String>,
    credentials: Vec<PasskeyCredential>,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct PasskeyCredential {
    id: String,
    name: String,
    created_at: String,
    last_used_at: Option<String>,
}

#[derive(Deserialize)]
pub struct StartRegistrationRequest {
    name: String,
}

#[derive(Serialize)]
pub struct RegistrationStartResponse {
    challenge_id: String,
    options: CreationChallengeResponse,
}

#[derive(Deserialize)]
pub struct FinishRegistrationRequest {
    challenge_id: String,
    credential: RegisterPublicKeyCredential,
}

#[derive(Serialize)]
pub struct AuthenticationStartResponse {
    challenge_id: String,
    options: RequestChallengeResponse,
}

#[derive(Deserialize)]
pub struct FinishAuthenticationRequest {
    challenge_id: String,
    credential: PublicKeyCredential,
}

struct StoredPasskey {
    id: String,
    credential: Passkey,
}

impl PasskeyService {
    pub fn new(config: &Config) -> anyhow::Result<Self> {
        let Some(configured_origin) = config.webauthn_origin.as_deref() else {
            return Ok(Self::disabled());
        };
        let origin = Url::parse(configured_origin)
            .with_context(|| "SERVICECOMPASS_WEBAUTHN_ORIGIN 不是有效 URL")?;
        validate_origin(&origin)?;
        let rp_id = config
            .webauthn_rp_id
            .clone()
            .or_else(|| origin.host_str().map(ToOwned::to_owned))
            .context("无法从 WebAuthn Origin 推导 RP ID")?;
        let webauthn = WebauthnBuilder::new(&rp_id, &origin)
            .context("WebAuthn RP ID 与 Origin 不匹配")?
            .rp_name("ServiceCompass")
            .build()
            .context("无法初始化 WebAuthn")?;

        Ok(Self {
            webauthn: Some(webauthn),
            origin: Some(origin.origin().ascii_serialization()),
            rp_id: Some(rp_id),
            registration_challenges: Mutex::new(HashMap::new()),
            authentication_challenges: Mutex::new(HashMap::new()),
        })
    }

    fn disabled() -> Self {
        Self {
            webauthn: None,
            origin: None,
            rp_id: None,
            registration_challenges: Mutex::new(HashMap::new()),
            authentication_challenges: Mutex::new(HashMap::new()),
        }
    }

    fn webauthn(&self) -> AppResult<&Webauthn> {
        self.webauthn.as_ref().ok_or_else(|| {
            AppError::Validation("Passkey 未启用，请配置 SERVICECOMPASS_WEBAUTHN_ORIGIN".into())
        })
    }

    pub fn secure_cookie(&self) -> bool {
        self.origin
            .as_deref()
            .is_some_and(|origin| origin.starts_with("https://"))
    }
}

pub async fn status(State(state): State<AppState>) -> AppResult<Json<PasskeyStatus>> {
    let enabled = state.passkeys.webauthn.is_some();
    let available = if enabled {
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM passkey_credentials WHERE admin_user_id = 1",
        )
        .fetch_one(&state.pool)
        .await?
            > 0
    } else {
        false
    };
    Ok(Json(PasskeyStatus { enabled, available }))
}

pub async fn list_credentials(State(state): State<AppState>) -> AppResult<Json<PasskeyOverview>> {
    let credentials = sqlx::query_as(
        "SELECT id, name, created_at, last_used_at FROM passkey_credentials \
         WHERE admin_user_id = 1 ORDER BY created_at",
    )
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(PasskeyOverview {
        enabled: state.passkeys.webauthn.is_some(),
        origin: state.passkeys.origin.clone(),
        rp_id: state.passkeys.rp_id.clone(),
        credentials,
    }))
}

pub async fn start_registration(
    State(state): State<AppState>,
    Json(input): Json<StartRegistrationRequest>,
) -> AppResult<Json<RegistrationStartResponse>> {
    let name = input.name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(AppError::Validation(
            "Passkey 名称需要为 1 到 80 个字符".into(),
        ));
    }
    let webauthn = state.passkeys.webauthn()?;
    let (username, user_id): (String, String) =
        sqlx::query_as("SELECT username, passkey_user_id FROM admin_users WHERE id = 1")
            .fetch_one(&state.pool)
            .await?;
    let user_id = Uuid::parse_str(&user_id)
        .context("管理员 Passkey 用户标识无效")
        .map_err(AppError::Internal)?;
    let existing = load_passkeys(&state).await?;
    let exclude_credentials = (!existing.is_empty()).then(|| {
        existing
            .iter()
            .map(|item| item.credential.cred_id().clone())
            .collect()
    });
    let (options, registration_state) = webauthn
        .start_passkey_registration(user_id, &username, &username, exclude_credentials)
        .map_err(|error| webauthn_error("创建 Passkey 注册挑战失败", error))?;
    let challenge_id = Uuid::new_v4().to_string();
    let mut challenges = state.passkeys.registration_challenges.lock().await;
    prepare_challenge_map(&mut challenges)?;
    challenges.insert(
        challenge_id.clone(),
        PendingRegistration {
            state: registration_state,
            name: name.to_owned(),
            created_at: Instant::now(),
        },
    );
    Ok(Json(RegistrationStartResponse {
        challenge_id,
        options,
    }))
}

pub async fn finish_registration(
    State(state): State<AppState>,
    Json(input): Json<FinishRegistrationRequest>,
) -> AppResult<Json<PasskeyCredential>> {
    let pending = state
        .passkeys
        .registration_challenges
        .lock()
        .await
        .remove(&input.challenge_id)
        .ok_or_else(expired_challenge_error)?;
    ensure_not_expired(pending.created_at)?;
    let passkey = state
        .passkeys
        .webauthn()?
        .finish_passkey_registration(&input.credential, &pending.state)
        .map_err(|error| webauthn_error("Passkey 注册验证失败", error))?;
    let credential_id = serde_json::to_string(passkey.cred_id())
        .context("无法序列化 Passkey 凭据标识")
        .map_err(AppError::Internal)?;
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM passkey_credentials WHERE credential_id = ?)",
    )
    .bind(&credential_id)
    .fetch_one(&state.pool)
    .await?;
    if exists {
        return Err(AppError::Conflict);
    }
    let credential_json = serde_json::to_string(&passkey)
        .context("无法序列化 Passkey 凭据")
        .map_err(AppError::Internal)?;
    let credential = PasskeyCredential {
        id: Uuid::new_v4().to_string(),
        name: pending.name,
        created_at: chrono::Utc::now().to_rfc3339(),
        last_used_at: None,
    };
    sqlx::query(
        "INSERT INTO passkey_credentials \
         (id, admin_user_id, name, credential_id, credential_json, created_at) \
         VALUES (?, 1, ?, ?, ?, ?)",
    )
    .bind(&credential.id)
    .bind(&credential.name)
    .bind(credential_id)
    .bind(credential_json)
    .bind(&credential.created_at)
    .execute(&state.pool)
    .await?;
    tracing::info!(name = credential.name, "管理员已注册 Passkey");
    Ok(Json(credential))
}

pub async fn delete_credential(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> AppResult<Json<serde_json::Value>> {
    let result = sqlx::query("DELETE FROM passkey_credentials WHERE id = ? AND admin_user_id = 1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    if result.rows_affected() == 0 {
        return Err(AppError::NotFound);
    }
    tracing::info!("管理员已删除 Passkey");
    Ok(Json(serde_json::json!({ "ok": true })))
}

pub async fn start_authentication(
    State(state): State<AppState>,
) -> AppResult<Json<AuthenticationStartResponse>> {
    let webauthn = state.passkeys.webauthn()?;
    let credentials = load_passkeys(&state).await?;
    if credentials.is_empty() {
        return Err(AppError::Validation("尚未注册 Passkey".into()));
    }
    let passkeys: Vec<_> = credentials
        .iter()
        .map(|item| item.credential.clone())
        .collect();
    let (options, authentication_state) = webauthn
        .start_passkey_authentication(&passkeys)
        .map_err(|error| webauthn_error("创建 Passkey 登录挑战失败", error))?;
    let challenge_id = Uuid::new_v4().to_string();
    let mut challenges = state.passkeys.authentication_challenges.lock().await;
    prepare_challenge_map(&mut challenges)?;
    challenges.insert(
        challenge_id.clone(),
        PendingAuthentication {
            state: authentication_state,
            created_at: Instant::now(),
        },
    );
    Ok(Json(AuthenticationStartResponse {
        challenge_id,
        options,
    }))
}

pub async fn finish_authentication(
    State(state): State<AppState>,
    Json(input): Json<FinishAuthenticationRequest>,
) -> AppResult<impl IntoResponse> {
    let pending = state
        .passkeys
        .authentication_challenges
        .lock()
        .await
        .remove(&input.challenge_id)
        .ok_or(AppError::Unauthorized)?;
    if pending.created_at.elapsed() > CHALLENGE_TTL {
        return Err(AppError::Unauthorized);
    }
    let result = state
        .passkeys
        .webauthn()?
        .finish_passkey_authentication(&input.credential, &pending.state)
        .map_err(|error| {
            tracing::warn!(?error, "Passkey 登录验证失败");
            AppError::Unauthorized
        })?;
    let mut credentials = load_passkeys(&state).await?;
    let matching = credentials.iter_mut().find_map(|item| {
        item.credential
            .update_credential(&result)
            .map(|_| (&item.id, &item.credential))
    });
    let Some((credential_id, credential)) = matching else {
        return Err(AppError::Unauthorized);
    };
    let credential_json = serde_json::to_string(credential)
        .context("无法序列化已更新的 Passkey 凭据")
        .map_err(AppError::Internal)?;
    let used_at = chrono::Utc::now().to_rfc3339();
    let updated = sqlx::query(
        "UPDATE passkey_credentials SET credential_json = ?, last_used_at = ? \
         WHERE id = ? AND admin_user_id = 1",
    )
    .bind(credential_json)
    .bind(used_at)
    .bind(credential_id)
    .execute(&state.pool)
    .await?;
    if updated.rows_affected() == 0 {
        return Err(AppError::Unauthorized);
    }
    let username: String = sqlx::query_scalar("SELECT username FROM admin_users WHERE id = 1")
        .fetch_one(&state.pool)
        .await?;
    let (token, response) = create_session(&state, username.clone()).await;
    tracing::info!(username, "管理员使用 Passkey 登录成功");
    Ok((
        [(
            SET_COOKIE,
            session_cookie(&token, state.passkeys.secure_cookie()),
        )],
        Json(response),
    ))
}

async fn load_passkeys(state: &AppState) -> AppResult<Vec<StoredPasskey>> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT id, credential_json FROM passkey_credentials \
         WHERE admin_user_id = 1 ORDER BY created_at",
    )
    .fetch_all(&state.pool)
    .await?;
    rows.into_iter()
        .map(|(id, credential_json)| {
            let credential = serde_json::from_str(&credential_json)
                .with_context(|| format!("Passkey 凭据 {id} 数据损坏"))
                .map_err(AppError::Internal)?;
            Ok(StoredPasskey { id, credential })
        })
        .collect()
}

fn prepare_challenge_map<T>(challenges: &mut HashMap<String, T>) -> AppResult<()>
where
    T: ChallengeCreatedAt,
{
    challenges.retain(|_, challenge| challenge.created_at().elapsed() <= CHALLENGE_TTL);
    if challenges.len() >= MAX_PENDING_CHALLENGES {
        return Err(AppError::Validation("Passkey 请求过多，请稍后重试".into()));
    }
    Ok(())
}

trait ChallengeCreatedAt {
    fn created_at(&self) -> Instant;
}

impl ChallengeCreatedAt for PendingRegistration {
    fn created_at(&self) -> Instant {
        self.created_at
    }
}

impl ChallengeCreatedAt for PendingAuthentication {
    fn created_at(&self) -> Instant {
        self.created_at
    }
}

fn ensure_not_expired(created_at: Instant) -> AppResult<()> {
    if created_at.elapsed() > CHALLENGE_TTL {
        return Err(expired_challenge_error());
    }
    Ok(())
}

fn expired_challenge_error() -> AppError {
    AppError::Validation("Passkey 请求已失效，请重试".into())
}

fn webauthn_error(message: &str, error: impl std::fmt::Debug) -> AppError {
    tracing::warn!(?error, "{message}");
    AppError::Validation(message.into())
}

fn validate_origin(origin: &Url) -> anyhow::Result<()> {
    if origin.cannot_be_a_base()
        || !origin.username().is_empty()
        || origin.password().is_some()
        || origin.path() != "/"
        || origin.query().is_some()
        || origin.fragment().is_some()
    {
        bail!("SERVICECOMPASS_WEBAUTHN_ORIGIN 只能包含协议、主机名和端口");
    }
    let host = origin.host_str().context("WebAuthn Origin 缺少主机名")?;
    let local = host == "localhost" || host == "127.0.0.1" || host == "::1";
    if origin.scheme() != "https" && !(origin.scheme() == "http" && local) {
        bail!("WebAuthn 仅支持 HTTPS，localhost 开发环境除外");
    }
    Ok(())
}
