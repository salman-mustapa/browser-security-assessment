use std::time::Duration as StdDuration;

use chrono::{Duration, Utc};
use serde_json::json;
use sqlx::SqlitePool;
use tokio::sync::watch;
use uuid::Uuid;

use crate::db;
use crate::domain::assessment::AssessmentEvent;
use crate::error::AppResult;
use crate::events::{EventBus, RealtimeEvent};
use crate::media_relay::MediaSignalHub;

/// Detects connected assessment sessions that stopped sending heartbeats
/// (e.g., browser closed or network lost) and marks them disconnected cleanly.
pub async fn check_timed_out_sessions(
    pool: &SqlitePool,
    event_bus: &EventBus,
    media_hub: &MediaSignalHub,
    timeout_secs: i64,
) -> AppResult<u64> {
    let now_dt = Utc::now();
    let now = now_dt.to_rfc3339();
    let cutoff = (now_dt - Duration::seconds(timeout_secs)).to_rfc3339();

    let stale = db::sessions::list_timed_out_connected(pool, &cutoff).await?;
    let mut disconnected_count = 0u64;

    for session in stale {
        let was_cam_active = session.camera_stream_status == "active";
        let updated = db::sessions::mark_disconnected(pool, &session.id, &now).await?;
        if updated == 0 {
            continue;
        }
        disconnected_count += 1;
        media_hub.clear_session(&session.id);

        if was_cam_active {
            let _ = db::assessments::update_latest_camera_stream(
                pool,
                &session.id,
                "stopped",
                None,
                None,
            )
            .await;

            let cam_evt = AssessmentEvent {
                id: Uuid::new_v4().to_string(),
                session_id: session.id.clone(),
                campaign_id: session.campaign_id.clone(),
                event_type: "camera_stream_stopped".to_string(),
                summary: "Camera stream stopped (session disconnected)".to_string(),
                metadata_json: Some(json!({ "reason": "heartbeat_timeout" }).to_string()),
                ip_address: None,
                created_at: now.clone(),
            };
            let _ = db::assessments::insert_event(pool, &cam_evt).await;
            event_bus.publish(RealtimeEvent {
                id: cam_evt.id,
                event_type: cam_evt.event_type,
                campaign_id: cam_evt.campaign_id,
                session_id: cam_evt.session_id,
                summary: cam_evt.summary,
                created_at: now_dt,
                metadata: None,
            });
        }

        let summary = format!(
            "Participant disconnected (no heartbeat for {timeout_secs}s)"
        );
        let evt = AssessmentEvent {
            id: Uuid::new_v4().to_string(),
            session_id: session.id.clone(),
            campaign_id: session.campaign_id.clone(),
            event_type: "session_disconnected".to_string(),
            summary: summary.clone(),
            metadata_json: Some(json!({ "reason": "heartbeat_timeout", "timeout_secs": timeout_secs }).to_string()),
            ip_address: None,
            created_at: now.clone(),
        };
        let _ = db::assessments::insert_event(pool, &evt).await;
        event_bus.publish(RealtimeEvent {
            id: evt.id,
            event_type: evt.event_type,
            campaign_id: evt.campaign_id,
            session_id: evt.session_id,
            summary,
            created_at: now_dt,
            metadata: None,
        });
    }

    Ok(disconnected_count)
}

pub fn spawn_heartbeat_monitor(
    pool: SqlitePool,
    event_bus: EventBus,
    media_hub: MediaSignalHub,
    timeout_secs: i64,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(StdDuration::from_secs(5));
        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    match check_timed_out_sessions(&pool, &event_bus, &media_hub, timeout_secs).await {
                        Ok(n) if n > 0 => {
                            tracing::info!(disconnected = n, "Marked stale sessions as disconnected");
                        }
                        Ok(_) => {}
                        Err(err) => {
                            tracing::error!(error = %err, "Heartbeat monitor check failed");
                        }
                    }
                }
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        tracing::info!("Heartbeat monitor stopping cleanly");
                        break;
                    }
                }
            }
        }
    });
}
