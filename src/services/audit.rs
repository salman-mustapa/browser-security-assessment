use chrono::Utc;
use serde_json::Value;
use sqlx::SqlitePool;
use uuid::Uuid;

use crate::db;
use crate::domain::audit::AuditLog;
use crate::domain::user::AuthenticatedUser;

pub struct AuditInput<'a> {
    pub actor: Option<&'a AuthenticatedUser>,
    pub actor_email_override: Option<&'a str>,
    pub action: &'a str,
    pub target_type: Option<&'a str>,
    pub target_id: Option<&'a str>,
    pub outcome: &'a str,
    pub ip_address: Option<&'a str>,
    pub user_agent: Option<&'a str>,
    pub details: Option<Value>,
}

pub async fn record_audit(pool: &SqlitePool, input: AuditInput<'_>) {
    let entry = AuditLog {
        id: Uuid::new_v4().to_string(),
        actor_user_id: input.actor.map(|u| u.user_id.clone()),
        actor_email: input
            .actor
            .map(|u| u.email.clone())
            .or_else(|| input.actor_email_override.map(ToString::to_string)),
        actor_role: input.actor.map(|u| u.role.as_str().to_string()),
        action: input.action.to_string(),
        target_type: input.target_type.map(ToString::to_string),
        target_id: input.target_id.map(ToString::to_string),
        outcome: input.outcome.to_string(),
        ip_address: input.ip_address.map(ToString::to_string),
        user_agent: input.user_agent.map(|ua| ua.chars().take(256).collect()),
        details_json: input.details.map(|v| v.to_string()),
        created_at: Utc::now().to_rfc3339(),
    };

    if let Err(err) = db::audit::insert_audit_log(pool, &entry).await {
        tracing::error!(error = %err, action = input.action, "Failed to write audit log");
    }
}
