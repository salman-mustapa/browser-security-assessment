use chrono::Utc;
use serde_json::json;
use sqlx::SqlitePool;

use crate::db;
use crate::domain::user::AuthenticatedUser;
use crate::error::{AppError, AppResult};
use crate::services::audit::{record_audit, AuditInput};

/// Protects spreadsheet tools from CSV formula injection on untrusted fields.
fn csv_safe(value: &str) -> String {
    if let Some(first) = value.chars().next() {
        if matches!(first, '=' | '+' | '-' | '@' | '\t' | '\r') {
            return format!("'{value}");
        }
    }
    value.to_string()
}

fn csv_opt(value: &Option<String>) -> String {
    value.as_deref().map(csv_safe).unwrap_or_default()
}

fn csv_opt_i64(value: Option<i64>) -> String {
    value.map(|v| v.to_string()).unwrap_or_default()
}

fn csv_opt_f64(value: Option<f64>) -> String {
    value.map(|v| format!("{v:.6}")).unwrap_or_default()
}

pub async fn export_csv(
    pool: &SqlitePool,
    actor: &AuthenticatedUser,
    campaign_id: Option<&str>,
    ip_address: Option<&str>,
    user_agent: Option<&str>,
) -> AppResult<String> {
    let rows = db::analytics::export_records(pool, campaign_id).await?;
    let mut wtr = csv::Writer::from_writer(Vec::new());

    wtr.write_record([
        "session_id",
        "campaign_name",
        "participant_identifier",
        "participant_name",
        "department",
        "session_status",
        "browser_name",
        "browser_version",
        "os_name",
        "os_version",
        "device_category",
        "screen_width",
        "screen_height",
        "language",
        "timezone",
        "ip_address",
        "ip_network_type",
        "ip_org",
        "ip_country",
        "ip_city",
        "ip_latitude",
        "ip_longitude",
        "geo_api_supported",
        "geo_initial_state",
        "geo_outcome",
        "geo_source_type",
        "gps_latitude",
        "gps_longitude",
        "gps_accuracy_m",
        "camera_api_supported",
        "camera_device_available",
        "camera_device_count",
        "camera_initial_state",
        "camera_outcome",
        "completed_at",
        "created_at",
    ])
    .map_err(|e| AppError::Internal(e.into()))?;

    for r in &rows {
        wtr.write_record([
            csv_safe(&r.session_id),
            csv_safe(&r.campaign_name),
            csv_opt(&r.participant_identifier),
            csv_opt(&r.participant_name),
            csv_opt(&r.department),
            csv_safe(&r.session_status),
            csv_opt(&r.browser_name),
            csv_opt(&r.browser_version),
            csv_opt(&r.os_name),
            csv_opt(&r.os_version),
            csv_opt(&r.device_category),
            csv_opt_i64(r.screen_width),
            csv_opt_i64(r.screen_height),
            csv_opt(&r.language),
            csv_opt(&r.timezone),
            csv_opt(&r.ip_address),
            csv_opt(&r.ip_network_type),
            csv_opt(&r.ip_org),
            csv_opt(&r.ip_country),
            csv_opt(&r.ip_city),
            csv_opt_f64(r.ip_latitude),
            csv_opt_f64(r.ip_longitude),
            csv_opt_i64(r.geo_api_supported),
            csv_opt(&r.geo_initial_state),
            csv_opt(&r.geo_outcome),
            csv_opt(&r.geo_source_type),
            csv_opt_f64(r.gps_latitude),
            csv_opt_f64(r.gps_longitude),
            csv_opt_f64(r.gps_accuracy_m),
            csv_opt_i64(r.camera_api_supported),
            csv_opt_i64(r.camera_device_available),
            csv_opt_i64(r.camera_device_count),
            csv_opt(&r.camera_initial_state),
            csv_opt(&r.camera_outcome),
            csv_opt(&r.completed_at),
            csv_safe(&r.created_at),
        ])
        .map_err(|e| AppError::Internal(e.into()))?;
    }

    let bytes = wtr.into_inner().map_err(|e| AppError::Internal(e.into()))?;
    let csv_body = String::from_utf8(bytes).map_err(|e| AppError::Internal(e.into()))?;

    record_audit(
        pool,
        AuditInput {
            actor: Some(actor),
            actor_email_override: None,
            action: "report.exported.csv",
            target_type: Some("campaign"),
            target_id: campaign_id,
            outcome: "success",
            ip_address,
            user_agent,
            details: Some(json!({ "row_count": rows.len() })),
        },
    )
    .await;

    Ok(csv_body)
}

pub async fn export_json(
    pool: &SqlitePool,
    actor: &AuthenticatedUser,
    campaign_id: Option<&str>,
    ip_address: Option<&str>,
    user_agent: Option<&str>,
) -> AppResult<String> {
    let rows = db::analytics::export_records(pool, campaign_id).await?;
    let payload = json!({
        "exported_at": Utc::now().to_rfc3339(),
        "exported_by": actor.email,
        "campaign_filter": campaign_id,
        "record_count": rows.len(),
        "records": rows,
    });

    let body = serde_json::to_string_pretty(&payload).map_err(|e| AppError::Internal(e.into()))?;

    record_audit(
        pool,
        AuditInput {
            actor: Some(actor),
            actor_email_override: None,
            action: "report.exported.json",
            target_type: Some("campaign"),
            target_id: campaign_id,
            outcome: "success",
            ip_address,
            user_agent,
            details: Some(json!({ "row_count": rows.len() })),
        },
    )
    .await;

    Ok(body)
}
