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

#[derive(Debug, Default, Clone, Copy)]
pub struct HeartbeatSweepResult {
    pub expired: u64,
    pub marked_stale: u64,
    pub disconnected: u64,
}

/// Two-stage server-side lifecycle sweep:
/// 1. Expire sessions past TTL (never reversible).
/// 2. Transition active/background sessions with missed heartbeats >= `stale_after_secs` to `stale`.
/// 3. Transition active/background/stale sessions past `disconnect_grace_secs` to `disconnected`.
pub async fn check_session_timeouts(
    pool: &SqlitePool,
    event_bus: &EventBus,
    media_hub: &MediaSignalHub,
    stale_after_secs: i64,
    disconnect_grace_secs: i64,
) -> AppResult<HeartbeatSweepResult> {
    let now_dt = Utc::now();
    let now = now_dt.to_rfc3339();
    let stale_cutoff = (now_dt - Duration::seconds(stale_after_secs)).to_rfc3339();
    let disconnect_cutoff = (now_dt - Duration::seconds(disconnect_grace_secs)).to_rfc3339();

    let mut result = HeartbeatSweepResult::default();

    // 1. Expire overdue sessions cleanly
    result.expired = db::sessions::expire_overdue_sessions(pool, &now).await?;

    // 2. Mark sessions that missed heartbeats past `stale_after_secs` (but within disconnect grace) as `stale`
    let stale_candidates = db::sessions::list_stale_candidates(pool, &stale_cutoff).await?;
    for session in stale_candidates {
        // Skip if already past disconnect_grace_secs — step 3 will transition directly to disconnected
        if session
            .last_heartbeat_at
            .as_deref()
            .map(|hb| hb <= disconnect_cutoff.as_str())
            .unwrap_or(false)
        {
            continue;
        }
        let changed = db::sessions::mark_stale(pool, &session.id, &now).await?;
        if changed == 0 {
            continue;
        }
        result.marked_stale += 1;

        let summary = format!(
            "Session became stale (no heartbeat for {stale_after_secs}s; grace period {disconnect_grace_secs}s)"
        );
        let evt = AssessmentEvent {
            id: Uuid::new_v4().to_string(),
            session_id: session.id.clone(),
            campaign_id: session.campaign_id.clone(),
            event_type: "session_stale".to_string(),
            summary: summary.clone(),
            metadata_json: Some(
                json!({
                    "stale_after_secs": stale_after_secs,
                    "disconnect_grace_secs": disconnect_grace_secs
                })
                .to_string(),
            ),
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

    // 3. Disconnect sessions that exceeded the full disconnect grace period
    let disconnect_candidates =
        db::sessions::list_disconnect_candidates(pool, &disconnect_cutoff).await?;
    for session in disconnect_candidates {
        let was_cam_live = matches!(
            session.camera_stream_status.as_str(),
            "live" | "paused" | "reconnecting"
        );
        let reason = session
            .disconnect_reason
            .clone()
            .unwrap_or_else(|| "heartbeat_timeout".to_string());
        let updated = db::sessions::mark_disconnected(pool, &session.id, &reason, &now).await?;
        if updated == 0 {
            continue;
        }
        result.disconnected += 1;
        media_hub.clear_session(&session.id);

        if was_cam_live {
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
                summary: format!("Camera stream stopped (session disconnected: {reason})"),
                metadata_json: Some(json!({ "reason": reason }).to_string()),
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
            "Participant disconnected after {disconnect_grace_secs}s grace period ({reason})"
        );
        let evt = AssessmentEvent {
            id: Uuid::new_v4().to_string(),
            session_id: session.id.clone(),
            campaign_id: session.campaign_id.clone(),
            event_type: "session_disconnected".to_string(),
            summary: summary.clone(),
            metadata_json: Some(
                json!({
                    "reason": reason,
                    "disconnect_grace_secs": disconnect_grace_secs
                })
                .to_string(),
            ),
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

    Ok(result)
}

/// Convenience helper preserved for tests/callers specifying a single disconnect timeout.
pub async fn check_timed_out_sessions(
    pool: &SqlitePool,
    event_bus: &EventBus,
    media_hub: &MediaSignalHub,
    timeout_secs: i64,
) -> AppResult<u64> {
    let stale_after = (timeout_secs / 2).max(5);
    let sweep =
        check_session_timeouts(pool, event_bus, media_hub, stale_after, timeout_secs).await?;
    Ok(sweep.disconnected)
}

pub fn spawn_heartbeat_monitor(
    pool: SqlitePool,
    event_bus: EventBus,
    media_hub: MediaSignalHub,
    stale_after_secs: i64,
    disconnect_grace_secs: i64,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(StdDuration::from_secs(5));
        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    match check_session_timeouts(
                        &pool,
                        &event_bus,
                        &media_hub,
                        stale_after_secs,
                        disconnect_grace_secs,
                    )
                    .await
                    {
                        Ok(sweep) if sweep.marked_stale > 0 || sweep.disconnected > 0 || sweep.expired > 0 => {
                            tracing::info!(
                                expired = sweep.expired,
                                stale = sweep.marked_stale,
                                disconnected = sweep.disconnected,
                                "Heartbeat lifecycle sweep updated sessions"
                            );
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
