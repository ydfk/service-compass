use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, post},
};
use chrono::Utc;
use serde_json::Value;
use uuid::Uuid;

use crate::{
    error::{AppError, AppResult},
    models::notification::{
        NotificationChannelInput, NotificationChannelRow, NotificationChannelView,
        NotificationDeliveryView, NotificationEvent, NotificationRule, NotificationRuleInput,
    },
    notify,
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/notifications/channels",
            get(list_channels).post(create_channel),
        )
        .route(
            "/api/notifications/channels/{id}",
            get(get_channel).put(update_channel).delete(remove_channel),
        )
        .route("/api/notifications/channels/{id}/test", post(test_channel))
        .route("/api/notifications/deliveries", get(list_deliveries))
        .route(
            "/api/notifications/rules",
            get(list_rules).post(create_rule),
        )
        .route(
            "/api/notifications/rules/{id}",
            axum::routing::put(update_rule).delete(remove_rule),
        )
}

async fn list_channels(
    State(state): State<AppState>,
) -> AppResult<Json<Vec<NotificationChannelView>>> {
    let rows = sqlx::query_as::<_, NotificationChannelRow>(
        "SELECT * FROM notification_channels ORDER BY name",
    )
    .fetch_all(&state.pool)
    .await?;
    let views = rows
        .into_iter()
        .map(|row| channel_view(&state, row))
        .collect::<AppResult<Vec<_>>>()?;
    Ok(Json(views))
}

async fn get_channel(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> AppResult<Json<NotificationChannelView>> {
    let row = find_channel(&state, &id).await?;
    Ok(Json(channel_view(&state, row)?))
}

async fn create_channel(
    State(state): State<AppState>,
    Json(input): Json<NotificationChannelInput>,
) -> AppResult<Json<NotificationChannelView>> {
    validate_channel(&input, true)?;
    let id = Uuid::new_v4().to_string();
    save_channel(&state, &id, &input, true).await?;
    let row = find_channel(&state, &id).await?;
    Ok(Json(channel_view(&state, row)?))
}

async fn update_channel(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<NotificationChannelInput>,
) -> AppResult<Json<NotificationChannelView>> {
    if !save_channel(&state, &id, &input, false).await? {
        return Err(AppError::NotFound);
    }
    let row = find_channel(&state, &id).await?;
    Ok(Json(channel_view(&state, row)?))
}

async fn remove_channel(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let result = sqlx::query("DELETE FROM notification_channels WHERE id = ?")
        .bind(id)
        .execute(&state.pool)
        .await?;
    if result.rows_affected() == 0 {
        return Err(AppError::NotFound);
    }
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn test_channel(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> AppResult<Json<notify::SendResult>> {
    let channel = find_channel(&state, &id).await?;
    tracing::info!(channel_id = %id, channel_type = %channel.channel_type, "开始测试通知通道");
    let config = decrypt_channel_config(&state, &channel)
        .map_err(|_| AppError::Validation("通知通道配置无法解密，请重新保存通道配置".into()))?;
    let event = NotificationEvent {
        event_type: "test".into(),
        monitor_id: "test".into(),
        monitor_name: "通知测试".into(),
        check_label: "测试通知".into(),
        service_name: Some("ServiceCompass".into()),
        space_name: None,
        group_name: None,
        status: "up".into(),
        message: "这是一条 ServiceCompass 测试通知".into(),
        target: None,
        latency_ms: None,
        status_code: None,
        checked_at: Utc::now().to_rfc3339(),
    };
    let client = notify::http_client();
    let result = match notify::send(client, &channel.channel_type, &config, &event).await {
        Ok(result) => {
            record_test_delivery(&state, &channel, &result, None).await;
            result
        }
        Err(error) => {
            let message = notify::redact_sensitive_text(&error.to_string());
            let result = notify::failure_result(&error).unwrap_or_else(notify::SendResult::empty);
            record_test_delivery(&state, &channel, &result, Some(&message)).await;
            return Err(AppError::External(message));
        }
    };
    tracing::info!(channel_id = %id, status_code = result.status_code, "通知通道测试完成");
    Ok(Json(result))
}

async fn list_deliveries(
    State(state): State<AppState>,
) -> AppResult<Json<Vec<NotificationDeliveryView>>> {
    let rows = sqlx::query_as::<_, NotificationDeliveryView>(
        "SELECT d.id, d.monitor_id, m.name AS monitor_name, s.name AS service_name, \
         d.channel_id, c.name AS channel_name, c.channel_type, d.event_type, d.success, \
         d.request_method, d.request_url, d.request_payload, d.response_status_code, \
         d.response_summary, d.error_message, d.delivered_at \
         FROM notification_deliveries d \
         LEFT JOIN notification_channels c ON c.id = d.channel_id \
         LEFT JOIN monitors m ON m.id = d.monitor_id \
         LEFT JOIN services s ON s.id = m.service_id \
         ORDER BY d.delivered_at DESC LIMIT 500",
    )
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(rows))
}

async fn record_test_delivery(
    state: &AppState,
    channel: &NotificationChannelRow,
    result: &notify::SendResult,
    error_message: Option<&str>,
) {
    let success = error_message.is_none();
    let _ = sqlx::query(
        "INSERT INTO notification_deliveries (id, monitor_id, channel_id, event_type, success, \
         request_method, request_url, request_payload, response_status_code, response_summary, error_message, delivered_at) \
         VALUES (?, NULL, ?, 'test', ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(&channel.id)
    .bind(success)
    .bind((!result.request_method.is_empty()).then_some(&result.request_method))
    .bind((!result.request_url.is_empty()).then_some(&result.request_url))
    .bind((!result.request_payload.is_empty()).then_some(&result.request_payload))
    .bind((result.status_code > 0).then_some(i64::from(result.status_code)))
    .bind((!result.response_summary.is_empty()).then_some(&result.response_summary))
    .bind(error_message.map(notify::redact_sensitive_text))
    .bind(Utc::now().to_rfc3339())
    .execute(&state.pool)
    .await;
}

async fn list_rules(State(state): State<AppState>) -> AppResult<Json<Vec<NotificationRule>>> {
    let rows = sqlx::query_as::<_, NotificationRule>(
        "SELECT * FROM notification_rules ORDER BY created_at",
    )
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(rows))
}

async fn create_rule(
    State(state): State<AppState>,
    Json(input): Json<NotificationRuleInput>,
) -> AppResult<Json<NotificationRule>> {
    validate_rule(&input)?;
    let id = Uuid::new_v4().to_string();
    save_rule(&state, &id, &input, true).await?;
    Ok(Json(find_rule(&state, &id).await?))
}

async fn update_rule(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<NotificationRuleInput>,
) -> AppResult<Json<NotificationRule>> {
    validate_rule(&input)?;
    if !save_rule(&state, &id, &input, false).await? {
        return Err(AppError::NotFound);
    }
    Ok(Json(find_rule(&state, &id).await?))
}

async fn remove_rule(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let result = sqlx::query("DELETE FROM notification_rules WHERE id = ?")
        .bind(id)
        .execute(&state.pool)
        .await?;
    if result.rows_affected() == 0 {
        return Err(AppError::NotFound);
    }
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn find_channel(state: &AppState, id: &str) -> AppResult<NotificationChannelRow> {
    sqlx::query_as::<_, NotificationChannelRow>("SELECT * FROM notification_channels WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or(AppError::NotFound)
}

fn channel_view(
    state: &AppState,
    row: NotificationChannelRow,
) -> AppResult<NotificationChannelView> {
    let config = match decrypt_channel_config(state, &row) {
        Ok(config) => config,
        Err(error) => {
            tracing::warn!(
                channel_id = %row.id,
                channel_type = %row.channel_type,
                ?error,
                "通知通道配置无法解密，返回未配置状态"
            );
            return Ok(NotificationChannelView {
                id: row.id,
                name: row.name,
                channel_type: row.channel_type,
                enabled: row.enabled,
                configured: false,
                config: serde_json::json!({}),
            });
        }
    };
    let config = redact_channel_config(&row.channel_type, &config);
    Ok(NotificationChannelView {
        id: row.id,
        name: row.name,
        channel_type: row.channel_type,
        enabled: row.enabled,
        configured: true,
        config,
    })
}

/// 脱敏返回给前端的通知通道配置，避免泄露密钥、Token 和自定义请求头。
fn redact_channel_config(channel_type: &str, config: &Value) -> Value {
    let Some(source) = config.as_object() else {
        return serde_json::json!({});
    };
    let mut masked = source.clone();
    match channel_type {
        "bark" => {
            let has_device_key = masked
                .remove("device_key")
                .and_then(|value| value.as_str().map(|s| !s.trim().is_empty()))
                .unwrap_or(false);
            masked.insert("has_device_key".into(), Value::Bool(has_device_key));
        }
        "webhook" => {
            if let Some(raw_url) = masked.get("url").and_then(Value::as_str) {
                let redacted = notify::redact_sensitive_text(raw_url);
                let has_url_secret = redacted != raw_url;
                masked.insert("url".into(), Value::String(redacted));
                masked.insert("has_url_secret".into(), Value::Bool(has_url_secret));
            }
            let has_headers = masked
                .remove("headers")
                .and_then(|value| value.as_object().map(|obj| !obj.is_empty()))
                .unwrap_or(false);
            masked.insert("has_headers".into(), Value::Bool(has_headers));
        }
        "synology_chat" => {
            let mut has_token = masked
                .remove("token")
                .and_then(|value| value.as_str().map(|s| !s.trim().is_empty()))
                .unwrap_or(false);
            if let Some(raw_base) = masked.get("base_url").and_then(Value::as_str) {
                let redacted = notify::redact_sensitive_text(raw_base);
                if redacted != raw_base {
                    has_token = true;
                }
                masked.insert("base_url".into(), Value::String(redacted));
            }
            masked.insert("has_token".into(), Value::Bool(has_token));
        }
        _ => {}
    }
    Value::Object(masked)
}

/// 编辑通道时将前端留空或未修改的脱敏凭据字段合并回现有配置。
fn merge_channel_secrets(channel_type: &str, incoming: &Value, existing: Option<&Value>) -> Value {
    let Some(incoming_obj) = incoming.as_object() else {
        return incoming.clone();
    };
    let mut merged = incoming_obj.clone();
    let Some(existing_obj) = existing.and_then(Value::as_object) else {
        return Value::Object(merged);
    };
    match channel_type {
        "bark" => {
            let empty_key = merged
                .get("device_key")
                .and_then(Value::as_str)
                .is_none_or(|value| value.trim().is_empty());
            if empty_key && let Some(old_key) = existing_obj.get("device_key") {
                merged.insert("device_key".into(), old_key.clone());
            }
        }
        "webhook" => {
            let headers_missing = merged
                .get("headers")
                .is_none_or(Value::is_null);
            if headers_missing && let Some(old_headers) = existing_obj.get("headers") {
                merged.insert("headers".into(), old_headers.clone());
            }
            if let (Some(new_url), Some(old_url)) = (
                merged.get("url").and_then(Value::as_str),
                existing_obj.get("url").and_then(Value::as_str),
            ) && new_url.contains("***")
                && notify::redact_sensitive_text(old_url) == new_url
            {
                merged.insert("url".into(), Value::String(old_url.to_owned()));
            }
        }
        "synology_chat" => {
            if let (Some(new_base), Some(old_base)) = (
                merged.get("base_url").and_then(Value::as_str),
                existing_obj.get("base_url").and_then(Value::as_str),
            ) && new_base.contains("***")
                && notify::redact_sensitive_text(old_base) == new_base
            {
                merged.insert("base_url".into(), Value::String(old_base.to_owned()));
            }
            let empty_token = merged
                .get("token")
                .and_then(Value::as_str)
                .is_none_or(|value| value.trim().is_empty());
            if empty_token && let Some(old_token) = existing_obj.get("token") {
                merged.insert("token".into(), old_token.clone());
            }
        }
        _ => {}
    }
    Value::Object(merged)
}

fn decrypt_channel_config(state: &AppState, row: &NotificationChannelRow) -> anyhow::Result<Value> {
    let decrypted = state.secrets.decrypt(&row.config_secret)?;
    serde_json::from_str(&decrypted).map_err(Into::into)
}

async fn save_channel(
    state: &AppState,
    id: &str,
    input: &NotificationChannelInput,
    insert: bool,
) -> AppResult<bool> {
    let secret = if let Some(config) = &input.config {
        let effective_config = if insert {
            config.clone()
        } else {
            let existing_secret: String =
                sqlx::query_scalar("SELECT config_secret FROM notification_channels WHERE id = ?")
                    .bind(id)
                    .fetch_optional(&state.pool)
                    .await?
                    .ok_or(AppError::NotFound)?;
            let existing_config = state
                .secrets
                .decrypt(&existing_secret)
                .ok()
                .and_then(|value| serde_json::from_str::<Value>(&value).ok());
            merge_channel_secrets(&input.channel_type, config, existing_config.as_ref())
        };
        let validated_input = NotificationChannelInput {
            name: input.name.clone(),
            channel_type: input.channel_type.clone(),
            enabled: input.enabled,
            config: Some(effective_config.clone()),
        };
        validate_channel(&validated_input, insert)?;
        state
            .secrets
            .encrypt(&effective_config.to_string())
            .map_err(AppError::Internal)?
    } else if insert {
        return Err(AppError::Validation("通知配置不能为空".into()));
    } else {
        validate_channel(input, false)?;
        sqlx::query_scalar("SELECT config_secret FROM notification_channels WHERE id = ?")
            .bind(id)
            .fetch_optional(&state.pool)
            .await?
            .ok_or(AppError::NotFound)?
    };
    let now = Utc::now().to_rfc3339();
    let result = if insert {
        sqlx::query(
            "INSERT INTO notification_channels (id, name, channel_type, enabled, config_secret, created_at, updated_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(input.name.trim())
        .bind(&input.channel_type)
        .bind(input.enabled)
        .bind(secret)
        .bind(&now)
        .bind(&now)
        .execute(&state.pool)
        .await?
    } else {
        sqlx::query(
            "UPDATE notification_channels SET name = ?, channel_type = ?, enabled = ?, \
             config_secret = ?, updated_at = ? WHERE id = ?",
        )
        .bind(input.name.trim())
        .bind(&input.channel_type)
        .bind(input.enabled)
        .bind(secret)
        .bind(&now)
        .bind(id)
        .execute(&state.pool)
        .await?
    };
    Ok(result.rows_affected() > 0)
}

async fn find_rule(state: &AppState, id: &str) -> AppResult<NotificationRule> {
    sqlx::query_as::<_, NotificationRule>("SELECT * FROM notification_rules WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or(AppError::NotFound)
}

async fn save_rule(
    state: &AppState,
    id: &str,
    input: &NotificationRuleInput,
    insert: bool,
) -> AppResult<bool> {
    let now = Utc::now().to_rfc3339();
    let result = if insert {
        sqlx::query(
            "INSERT INTO notification_rules (id, monitor_id, channel_id, notify_on_down, notify_on_recovery, \
             notify_on_warning, cooldown_sec, enabled, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(&input.monitor_id)
        .bind(&input.channel_id)
        .bind(input.notify_on_down)
        .bind(input.notify_on_recovery)
        .bind(input.notify_on_warning)
        .bind(input.cooldown_sec)
        .bind(input.enabled)
        .bind(&now)
        .bind(&now)
        .execute(&state.pool)
        .await?
    } else {
        sqlx::query(
            "UPDATE notification_rules SET monitor_id = ?, channel_id = ?, notify_on_down = ?, \
             notify_on_recovery = ?, notify_on_warning = ?, cooldown_sec = ?, enabled = ?, updated_at = ? WHERE id = ?",
        )
        .bind(&input.monitor_id)
        .bind(&input.channel_id)
        .bind(input.notify_on_down)
        .bind(input.notify_on_recovery)
        .bind(input.notify_on_warning)
        .bind(input.cooldown_sec)
        .bind(input.enabled)
        .bind(&now)
        .bind(id)
        .execute(&state.pool)
        .await?
    };
    Ok(result.rows_affected() > 0)
}

fn validate_channel(input: &NotificationChannelInput, creating: bool) -> AppResult<()> {
    if input.name.trim().is_empty() {
        return Err(AppError::Validation("通知名称不能为空".into()));
    }
    if !matches!(
        input.channel_type.as_str(),
        "bark" | "webhook" | "synology_chat"
    ) {
        return Err(AppError::Validation("通知类型无效".into()));
    }
    if creating && input.config.is_none() {
        return Err(AppError::Validation("通知配置不能为空".into()));
    }
    if input.channel_type == "synology_chat"
        && let Some(config) = &input.config
    {
        crate::notify::synology_chat::validate_config(config)
            .map_err(|error| AppError::Validation(error.to_string()))?;
    }
    Ok(())
}

fn validate_rule(input: &NotificationRuleInput) -> AppResult<()> {
    if input.channel_id.is_empty() || input.cooldown_sec < 0 {
        return Err(AppError::Validation("通知通道或冷却时间无效".into()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{merge_channel_secrets, redact_channel_config};

    #[test]
    fn channel_config_redacts_sensitive_fields() {
        let bark = redact_channel_config(
            "bark",
            &json!({ "server_url": "https://api.day.app", "device_key": "secret-key" }),
        );
        assert!(bark.get("device_key").is_none());
        assert_eq!(bark["has_device_key"], true);

        let webhook = redact_channel_config(
            "webhook",
            &json!({
                "url": "https://example.com/hook?token=abc&foo=bar",
                "headers": { "Authorization": "Bearer xyz" }
            }),
        );
        assert_eq!(webhook["url"], "https://example.com/hook?token=***&foo=bar");
        assert_eq!(webhook["has_url_secret"], true);
        assert!(webhook.get("headers").is_none());
        assert_eq!(webhook["has_headers"], true);

        let synology = redact_channel_config(
            "synology_chat",
            &json!({
                "base_url": "https://nas.local/webapi/entry.cgi?method=incoming&token=tok123",
                "token": "tok123"
            }),
        );
        assert!(synology.get("token").is_none());
        assert_eq!(synology["has_token"], true);
        assert_eq!(
            synology["base_url"],
            "https://nas.local/webapi/entry.cgi?method=incoming&token=***"
        );
    }

    #[test]
    fn merge_channel_secrets_preserves_blank_or_masked_values() {
        let existing_bark = json!({ "server_url": "https://api.day.app", "device_key": "old-key" });
        let merged_bark = merge_channel_secrets(
            "bark",
            &json!({ "server_url": "https://bark.example.com", "device_key": "" }),
            Some(&existing_bark),
        );
        assert_eq!(merged_bark["device_key"], "old-key");
        assert_eq!(merged_bark["server_url"], "https://bark.example.com");

        let existing_webhook = json!({
            "url": "https://example.com/hook?token=real",
            "headers": { "Authorization": "Bearer keep" }
        });
        let merged_webhook = merge_channel_secrets(
            "webhook",
            &json!({ "url": "https://example.com/hook?token=***", "headers": null }),
            Some(&existing_webhook),
        );
        assert_eq!(merged_webhook["url"], "https://example.com/hook?token=real");
        assert_eq!(merged_webhook["headers"]["Authorization"], "Bearer keep");
    }
}
