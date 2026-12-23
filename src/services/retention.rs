use std::time::Duration as StdDuration;

use chrono::{Duration, Utc};
use serde_json::json;
use sqlx::SqlitePool;
use tokio::sync::watch;

use crate::db;
use crate::error::AppResult;
use crate::services::audit::{record_audit, AuditInput};

#[derive(Debug, Clone)]
pub struct RetentionSummary {
    pub expired_sessions: u64,
    pub purged_auth_sessions: u64,
    pub purged_assessment_rows: u64,
    pub effective_default_days: i64,
}

pub async fn get_default_retention_days(pool: &SqlitePool, fallback_days: i64) -> i64 {
    db::audit::get_setting(pool, "default_retention_days")
        .await
        .ok()
        .flatten()
        .and_then(|s| s.value.parse::<i64>().ok())
        .map(|d| d.clamp(1, 3650))
        .unwrap_or(fallback_days)
}

pub async fn run_retention_cycle(
    pool: &SqlitePool,
    fallback_default_days: i64,
) -> AppResult<RetentionSummary> {
    let now_dt = Utc::now();
    let now = now_dt.to_rfc3339();

    let expired_sessions = db::sessions::expire_overdue_sessions(pool, &now).await?;
    let purged_auth_sessions = db::users::purge_expired_auth_sessions(pool, &now).await?;

    let default_days = get_default_retention_days(pool, fallback_default_days).await;
    let campaigns = db::campaigns::list_campaigns_with_stats(pool).await?;

    let mut purged_assessment_rows = 0u64;
    for c in campaigns {
        let days = c.retention_days.unwrap_or(default_days).clamp(1, 3650);
        let cutoff = (now_dt - Duration::days(days)).to_rfc3339();
        purged_assessment_rows +=
            db::analytics::purge_assessments_before(pool, Some(&c.id), &cutoff).await?;
    }

    if expired_sessions > 0 || purged_auth_sessions > 0 || purged_assessment_rows > 0 {
        record_audit(
            pool,
            AuditInput {
                actor: None,
                actor_email_override: Some("system@retention-worker"),
                action: "retention.cycle.completed",
                target_type: Some("system"),
                target_id: None,
                outcome: "success",
                ip_address: None,
                user_agent: None,
                details: Some(json!({
                    "expired_sessions": expired_sessions,
                    "purged_auth_sessions": purged_auth_sessions,
                    "purged_assessment_rows": purged_assessment_rows,
                    "default_retention_days": default_days
                })),
            },
        )
        .await;
    }

    Ok(RetentionSummary {
        expired_sessions,
        purged_auth_sessions,
        purged_assessment_rows,
        effective_default_days: default_days,
    })
}

pub fn spawn_retention_worker(
    pool: SqlitePool,
    default_retention_days: i64,
    interval_secs: u64,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(StdDuration::from_secs(interval_secs));
        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    match run_retention_cycle(&pool, default_retention_days).await {
                        Ok(summary) => {
                            tracing::debug!(
                                expired = summary.expired_sessions,
                                purged_auth = summary.purged_auth_sessions,
                                purged_rows = summary.purged_assessment_rows,
                                "Retention maintenance cycle completed"
                            );
                        }
                        Err(err) => {
                            tracing::error!(error = %err, "Retention maintenance cycle failed");
                        }
                    }
                }
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        tracing::info!("Retention worker stopping cleanly");
                        break;
                    }
                }
            }
        }
    });
}
