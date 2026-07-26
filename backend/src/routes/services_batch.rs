use axum::{Json, Router, extract::State, routing::post};
use chrono::Utc;

use crate::{
    error::{AppError, AppResult},
    models::service::ServiceBatchInput,
    routes::monitors,
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/services/batch", post(batch_update))
}

async fn batch_update(
    State(state): State<AppState>,
    Json(input): Json<ServiceBatchInput>,
) -> AppResult<Json<serde_json::Value>> {
    validate_batch(&state, &input).await?;
    let service_ids = unique_values(&input.ids);
    let updated = update_services(&state, &service_ids, &input).await?;
    if updated == 0 {
        return Err(AppError::NotFound);
    }
    if let Some(notify_enabled) = input.status_notify_enabled {
        let channel_ids = input
            .status_notification_channel_ids
            .as_deref()
            .unwrap_or_default();
        update_notifications(&state, &service_ids, notify_enabled, channel_ids).await?;
    }
    tracing::info!(updated, "服务批量设置已更新");
    Ok(Json(serde_json::json!({ "ok": true, "updated": updated })))
}

async fn update_services(
    state: &AppState,
    service_ids: &[String],
    input: &ServiceBatchInput,
) -> AppResult<u64> {
    let now = Utc::now().to_rfc3339();
    let mut transaction = state.pool.begin().await?;
    let mut updated = 0_u64;
    for service_id in service_ids {
        let result =
            match (&input.group_id, input.enabled) {
                (Some(group_id), Some(enabled)) => sqlx::query(
                    "UPDATE services SET group_id = ?, enabled = ?, updated_at = ? WHERE id = ?",
                )
                .bind(group_id)
                .bind(enabled)
                .bind(&now)
                .bind(service_id)
                .execute(&mut *transaction)
                .await?,
                (Some(group_id), None) => {
                    sqlx::query("UPDATE services SET group_id = ?, updated_at = ? WHERE id = ?")
                        .bind(group_id)
                        .bind(&now)
                        .bind(service_id)
                        .execute(&mut *transaction)
                        .await?
                }
                (None, Some(enabled)) => {
                    sqlx::query("UPDATE services SET enabled = ?, updated_at = ? WHERE id = ?")
                        .bind(enabled)
                        .bind(&now)
                        .bind(service_id)
                        .execute(&mut *transaction)
                        .await?
                }
                (None, None) => {
                    let exists: bool =
                        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM services WHERE id = ?)")
                            .bind(service_id)
                            .fetch_one(&mut *transaction)
                            .await?;
                    updated += u64::from(exists);
                    continue;
                }
            };
        updated += result.rows_affected();
    }
    transaction.commit().await?;
    Ok(updated)
}

async fn update_notifications(
    state: &AppState,
    service_ids: &[String],
    enabled: bool,
    channel_ids: &[String],
) -> AppResult<()> {
    for service_id in service_ids {
        let monitor_ids: Vec<String> =
            sqlx::query_scalar("SELECT id FROM monitors WHERE service_id = ?")
                .bind(service_id)
                .fetch_all(&state.pool)
                .await?;
        for monitor_id in monitor_ids {
            monitors::save_notification_rules(
                state,
                &monitor_id,
                enabled,
                channel_ids,
                true,
                true,
                true,
            )
            .await?;
        }
    }
    Ok(())
}

async fn validate_batch(state: &AppState, input: &ServiceBatchInput) -> AppResult<()> {
    if input.ids.is_empty() || input.ids.len() > 200 {
        return Err(AppError::Validation("请选择 1 到 200 个服务".into()));
    }
    if input.group_id.is_none() && input.enabled.is_none() && input.status_notify_enabled.is_none()
    {
        return Err(AppError::Validation("请至少选择一项批量修改内容".into()));
    }
    if let Some(group_id) = input.group_id.as_deref() {
        validate_group(state, group_id).await?;
    }
    if input.status_notify_enabled == Some(true) {
        validate_channels(
            state,
            input
                .status_notification_channel_ids
                .as_deref()
                .unwrap_or_default(),
        )
        .await?;
    }
    Ok(())
}

async fn validate_group(state: &AppState, group_id: &str) -> AppResult<()> {
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM groups WHERE id = ?)")
        .bind(group_id)
        .fetch_one(&state.pool)
        .await?;
    if !exists {
        return Err(AppError::Validation("目标分组不存在".into()));
    }
    Ok(())
}

async fn validate_channels(state: &AppState, channel_ids: &[String]) -> AppResult<()> {
    if channel_ids.is_empty() {
        return Err(AppError::Validation("开启通知时必须选择通知通道".into()));
    }
    for channel_id in unique_values(channel_ids) {
        let enabled: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM notification_channels WHERE id = ? AND enabled = 1)",
        )
        .bind(channel_id)
        .fetch_one(&state.pool)
        .await?;
        if !enabled {
            return Err(AppError::Validation("通知通道不存在或未启用".into()));
        }
    }
    Ok(())
}

fn unique_values(values: &[String]) -> Vec<String> {
    let mut unique = Vec::with_capacity(values.len());
    for value in values {
        if !unique.contains(value) {
            unique.push(value.clone());
        }
    }
    unique
}
