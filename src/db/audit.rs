use sqlx::SqlitePool;

use crate::domain::audit::{AppSetting, AuditLog};
use crate::error::AppResult;

pub async fn insert_audit_log(pool: &SqlitePool, entry: &AuditLog) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO audit_logs (id, actor_user_id, actor_email, actor_role, action, \
         target_type, target_id, outcome, ip_address, user_agent, details_json, created_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&entry.id)
    .bind(&entry.actor_user_id)
    .bind(&entry.actor_email)
    .bind(&entry.actor_role)
    .bind(&entry.action)
    .bind(&entry.target_type)
    .bind(&entry.target_id)
    .bind(&entry.outcome)
    .bind(&entry.ip_address)
    .bind(&entry.user_agent)
    .bind(&entry.details_json)
    .bind(&entry.created_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn list_audit_logs(pool: &SqlitePool, limit: i64) -> AppResult<Vec<AuditLog>> {
    let rows = sqlx::query_as::<_, AuditLog>(
        "SELECT id, actor_user_id, actor_email, actor_role, action, target_type, target_id, \
         outcome, ip_address, user_agent, details_json, created_at \
         FROM audit_logs ORDER BY created_at DESC LIMIT ?",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn get_setting(pool: &SqlitePool, key: &str) -> AppResult<Option<AppSetting>> {
    let row = sqlx::query_as::<_, AppSetting>(
        "SELECT key, value, updated_by, updated_at FROM app_settings WHERE key = ?",
    )
    .bind(key)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

pub async fn upsert_setting(
    pool: &SqlitePool,
    key: &str,
    value: &str,
    updated_by: Option<&str>,
    now: &str,
) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO app_settings (key, value, updated_by, updated_at) \
         VALUES (?, ?, ?, ?) \
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_by = excluded.updated_by, updated_at = excluded.updated_at",
    )
    .bind(key)
    .bind(value)
    .bind(updated_by)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(())
}
