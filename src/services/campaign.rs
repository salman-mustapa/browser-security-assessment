use chrono::{Duration, Utc};
use serde_json::json;
use sqlx::SqlitePool;
use uuid::Uuid;

use crate::db;
use crate::domain::assessment::AssessmentEvent;
use crate::domain::campaign::{Campaign, CampaignStatus, Participant};
use crate::domain::session::AssessmentSession;
use crate::domain::user::AuthenticatedUser;
use crate::error::{AppError, AppResult};
use crate::events::{EventBus, RealtimeEvent};
use crate::media_relay::MediaSignalHub;
use crate::security::tokens::generate_url_token;
use crate::services::audit::{record_audit, AuditInput};

pub struct CreateCampaignInput {
    pub name: String,
    pub description: Option<String>,
    pub authorization_notice: String,
    pub collect_geolocation: bool,
    pub collect_camera_permission: bool,
    pub default_session_ttl_hours: i64,
    pub default_max_visits: i64,
    pub retention_days: Option<i64>,
    pub whatsapp_number: Option<String>,
    pub whatsapp_message: Option<String>,
    pub activate_immediately: bool,
}

pub struct UpdateCampaignInput {
    pub name: String,
    pub description: Option<String>,
    pub status: CampaignStatus,
    pub authorization_notice: String,
    pub collect_geolocation: bool,
    pub collect_camera_permission: bool,
    pub default_session_ttl_hours: i64,
    pub default_max_visits: i64,
    pub retention_days: Option<i64>,
    pub whatsapp_number: Option<String>,
    pub whatsapp_message: Option<String>,
}

pub enum CampaignDeleteOutcome {
    Archived,
    Deleted(db::campaigns::CampaignDeletionStats),
}

pub struct CreateSessionInput {
    pub campaign_id: String,
    pub participant_id: Option<String>,
    pub ttl_hours: Option<i64>,
    pub max_visits: Option<i64>,
}

pub fn slugify(name: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = false;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !slug.is_empty() {
            slug.push('-');
            last_dash = true;
        }
    }
    let slug = slug.trim_matches('-').to_string();
    let suffix = &Uuid::new_v4().to_string()[..6];
    if slug.is_empty() {
        format!("campaign-{suffix}")
    } else {
        let truncated: String = slug.chars().take(48).collect();
        format!("{truncated}-{suffix}")
    }
}

pub async fn create_campaign(
    pool: &SqlitePool,
    actor: &AuthenticatedUser,
    input: CreateCampaignInput,
    ip_address: Option<&str>,
    user_agent: Option<&str>,
) -> AppResult<Campaign> {
    if !actor.role.can_manage_campaigns() {
        return Err(AppError::Forbidden);
    }

    let name = input.name.trim();
    if name.len() < 3 || name.len() > 120 {
        return Err(AppError::Validation(
            "Campaign name must be between 3 and 120 characters.".into(),
        ));
    }

    let notice = input.authorization_notice.trim();
    if notice.len() < 10 || notice.len() > 2000 {
        return Err(AppError::Validation(
            "Authorization notice must be between 10 and 2000 characters.".into(),
        ));
    }

    let ttl = input.default_session_ttl_hours.clamp(1, 2160);
    let max_visits = input.default_max_visits.clamp(1, 50);
    let retention = input.retention_days.map(|d| d.clamp(1, 3650));

    let whatsapp_number = input
        .whatsapp_number
        .map(|s| s.chars().filter(|c| c.is_ascii_digit()).collect::<String>())
        .filter(|s| !s.is_empty());
    if let Some(ref num) = whatsapp_number {
        if num.len() < 8 || num.len() > 15 {
            return Err(AppError::Validation(
                "WhatsApp number must contain 8 to 15 digits (international format without +)."
                    .into(),
            ));
        }
    }
    let whatsapp_message = input
        .whatsapp_message
        .map(|s| s.trim().chars().take(300).collect::<String>())
        .filter(|s| !s.is_empty());

    let now = Utc::now().to_rfc3339();
    let campaign = Campaign {
        id: Uuid::new_v4().to_string(),
        name: name.to_string(),
        slug: slugify(name),
        description: input
            .description
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        status: if input.activate_immediately {
            CampaignStatus::Active.as_str().to_string()
        } else {
            CampaignStatus::Draft.as_str().to_string()
        },
        authorization_notice: notice.to_string(),
        collect_geolocation: if input.collect_geolocation { 1 } else { 0 },
        collect_camera_permission: if input.collect_camera_permission {
            1
        } else {
            0
        },
        default_session_ttl_hours: ttl,
        default_max_visits: max_visits,
        retention_days: retention,
        whatsapp_number,
        whatsapp_message,
        archived_at: None,
        starts_at: if input.activate_immediately {
            Some(now.clone())
        } else {
            None
        },
        ends_at: None,
        created_by: Some(actor.user_id.clone()),
        created_at: now.clone(),
        updated_at: now,
    };

    db::campaigns::create_campaign(pool, &campaign).await?;

    record_audit(
        pool,
        AuditInput {
            actor: Some(actor),
            actor_email_override: None,
            action: "campaign.created",
            target_type: Some("campaign"),
            target_id: Some(&campaign.id),
            outcome: "success",
            ip_address,
            user_agent,
            details: Some(json!({ "name": campaign.name, "status": campaign.status })),
        },
    )
    .await;

    Ok(campaign)
}

pub async fn update_campaign(
    pool: &SqlitePool,
    actor: &AuthenticatedUser,
    campaign_id: &str,
    input: UpdateCampaignInput,
    ip_address: Option<&str>,
    user_agent: Option<&str>,
) -> AppResult<Campaign> {
    if !actor.role.can_manage_campaigns() {
        return Err(AppError::Forbidden);
    }

    let existing = db::campaigns::find_campaign_by_id(pool, campaign_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Campaign not found.".into()))?;

    let name = input.name.trim();
    if name.len() < 3 || name.len() > 120 {
        return Err(AppError::Validation(
            "Campaign name must be between 3 and 120 characters.".into(),
        ));
    }

    let notice = input.authorization_notice.trim();
    if notice.len() < 10 || notice.len() > 2000 {
        return Err(AppError::Validation(
            "Authorization notice must be between 10 and 2000 characters.".into(),
        ));
    }

    let whatsapp_number = input
        .whatsapp_number
        .map(|s| s.chars().filter(|c| c.is_ascii_digit()).collect::<String>())
        .filter(|s| !s.is_empty());
    if let Some(ref num) = whatsapp_number {
        if num.len() < 8 || num.len() > 15 {
            return Err(AppError::Validation(
                "WhatsApp number must contain 8 to 15 digits (international format without +)."
                    .into(),
            ));
        }
    }
    let whatsapp_message = input
        .whatsapp_message
        .map(|s| s.trim().chars().take(300).collect::<String>())
        .filter(|s| !s.is_empty());

    let now = Utc::now().to_rfc3339();
    let archived_at = if input.status == CampaignStatus::Archived {
        existing.archived_at.clone().or_else(|| Some(now.clone()))
    } else {
        None
    };

    let updated = Campaign {
        id: existing.id,
        name: name.to_string(),
        slug: existing.slug,
        description: input
            .description
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        status: input.status.as_str().to_string(),
        authorization_notice: notice.to_string(),
        collect_geolocation: if input.collect_geolocation { 1 } else { 0 },
        collect_camera_permission: if input.collect_camera_permission {
            1
        } else {
            0
        },
        default_session_ttl_hours: input.default_session_ttl_hours.clamp(1, 2160),
        default_max_visits: input.default_max_visits.clamp(1, 50),
        retention_days: input.retention_days.map(|d| d.clamp(1, 3650)),
        whatsapp_number,
        whatsapp_message,
        archived_at,
        starts_at: existing.starts_at,
        ends_at: existing.ends_at,
        created_by: existing.created_by,
        created_at: existing.created_at,
        updated_at: now,
    };

    db::campaigns::update_campaign(pool, &updated).await?;

    record_audit(
        pool,
        AuditInput {
            actor: Some(actor),
            actor_email_override: None,
            action: "campaign.updated",
            target_type: Some("campaign"),
            target_id: Some(&updated.id),
            outcome: "success",
            ip_address,
            user_agent,
            details: Some(json!({
                "name": updated.name,
                "status": updated.status,
                "default_session_ttl_hours": updated.default_session_ttl_hours,
                "default_max_visits": updated.default_max_visits,
                "retention_days": updated.retention_days,
                "whatsapp_configured": updated.whatsapp_number.is_some()
            })),
        },
    )
    .await;

    Ok(updated)
}

#[allow(clippy::too_many_arguments)]
pub async fn delete_or_archive_campaign(
    pool: &SqlitePool,
    event_bus: &EventBus,
    media_hub: &MediaSignalHub,
    actor: &AuthenticatedUser,
    campaign_id: &str,
    permanent: bool,
    ip_address: Option<&str>,
    user_agent: Option<&str>,
) -> AppResult<CampaignDeleteOutcome> {
    let existing = db::campaigns::find_campaign_by_id(pool, campaign_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Campaign not found.".into()))?;

    if !permanent {
        if !actor.role.can_manage_campaigns() {
            return Err(AppError::Forbidden);
        }
        let now = Utc::now().to_rfc3339();
        db::campaigns::update_campaign_status(pool, campaign_id, "archived", &now).await?;
        record_audit(
            pool,
            AuditInput {
                actor: Some(actor),
                actor_email_override: None,
                action: "campaign.archived",
                target_type: Some("campaign"),
                target_id: Some(campaign_id),
                outcome: "success",
                ip_address,
                user_agent,
                details: Some(json!({
                    "name": existing.name,
                    "retention_days": existing.retention_days
                })),
            },
        )
        .await;
        return Ok(CampaignDeleteOutcome::Archived);
    }

    // Permanent deletion requires Administrator privileges
    if !actor.role.is_admin() {
        record_audit(
            pool,
            AuditInput {
                actor: Some(actor),
                actor_email_override: None,
                action: "campaign.deleted",
                target_type: Some("campaign"),
                target_id: Some(campaign_id),
                outcome: "denied",
                ip_address,
                user_agent,
                details: Some(json!({ "reason": "admin_role_required" })),
            },
        )
        .await;
        return Err(AppError::Forbidden);
    }

    let stats = db::campaigns::delete_campaign_transactional(pool, campaign_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Campaign not found.".into()))?;

    // Immediately clean up in-memory signaling & ephemeral relay state for deleted sessions
    for sid in &stats.session_ids {
        media_hub.clear_session(sid);
    }

    event_bus.publish(RealtimeEvent {
        id: Uuid::new_v4().to_string(),
        event_type: "campaign_deleted".to_string(),
        campaign_id: campaign_id.to_string(),
        session_id: String::new(),
        summary: format!(
            "Campaign '{}' permanently deleted ({} sessions removed)",
            existing.name, stats.deleted_sessions
        ),
        created_at: Utc::now(),
        metadata: Some(json!({
            "deleted_sessions": stats.deleted_sessions,
            "deleted_browser_rows": stats.deleted_browser_rows,
            "deleted_geo_rows": stats.deleted_geo_rows,
            "deleted_camera_rows": stats.deleted_camera_rows,
            "deleted_event_rows": stats.deleted_event_rows
        })),
    });

    record_audit(
        pool,
        AuditInput {
            actor: Some(actor),
            actor_email_override: None,
            action: "campaign.deleted",
            target_type: Some("campaign"),
            target_id: Some(campaign_id),
            outcome: "success",
            ip_address,
            user_agent,
            details: Some(json!({
                "name": existing.name,
                "deleted_sessions": stats.deleted_sessions,
                "deleted_browser_rows": stats.deleted_browser_rows,
                "deleted_geo_rows": stats.deleted_geo_rows,
                "deleted_camera_rows": stats.deleted_camera_rows,
                "deleted_event_rows": stats.deleted_event_rows
            })),
        },
    )
    .await;

    Ok(CampaignDeleteOutcome::Deleted(stats))
}

pub async fn change_campaign_status(
    pool: &SqlitePool,
    actor: &AuthenticatedUser,
    campaign_id: &str,
    new_status: CampaignStatus,
    ip_address: Option<&str>,
    user_agent: Option<&str>,
) -> AppResult<()> {
    if !actor.role.can_manage_campaigns() {
        return Err(AppError::Forbidden);
    }

    let now = Utc::now().to_rfc3339();
    let rows =
        db::campaigns::update_campaign_status(pool, campaign_id, new_status.as_str(), &now).await?;
    if rows == 0 {
        return Err(AppError::NotFound("Campaign not found.".into()));
    }

    record_audit(
        pool,
        AuditInput {
            actor: Some(actor),
            actor_email_override: None,
            action: "campaign.status_updated",
            target_type: Some("campaign"),
            target_id: Some(campaign_id),
            outcome: "success",
            ip_address,
            user_agent,
            details: Some(json!({ "status": new_status.as_str() })),
        },
    )
    .await;

    Ok(())
}

pub async fn register_participant(
    pool: &SqlitePool,
    actor: &AuthenticatedUser,
    identifier: &str,
    display_name: &str,
    department: Option<&str>,
    notes: Option<&str>,
    ip_address: Option<&str>,
    user_agent: Option<&str>,
) -> AppResult<Participant> {
    if !actor.role.can_manage_campaigns() {
        return Err(AppError::Forbidden);
    }

    let identifier = identifier.trim();
    let display_name = display_name.trim();
    if identifier.len() < 2 || identifier.len() > 140 {
        return Err(AppError::Validation(
            "Participant identifier must be between 2 and 140 characters.".into(),
        ));
    }
    if display_name.len() < 2 || display_name.len() > 120 {
        return Err(AppError::Validation(
            "Participant name must be between 2 and 120 characters.".into(),
        ));
    }

    let now = Utc::now().to_rfc3339();
    let participant = Participant {
        id: Uuid::new_v4().to_string(),
        identifier: identifier.to_string(),
        display_name: display_name.to_string(),
        department: department
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string),
        notes: notes
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string),
        created_by: Some(actor.user_id.clone()),
        created_at: now.clone(),
        updated_at: now,
    };

    db::campaigns::create_participant(pool, &participant)
        .await
        .map_err(|e| match e {
            AppError::Database(ref sql_err)
                if sql_err.to_string().contains("UNIQUE constraint failed") =>
            {
                AppError::Conflict("A participant with this identifier already exists.".into())
            }
            other => other,
        })?;

    record_audit(
        pool,
        AuditInput {
            actor: Some(actor),
            actor_email_override: None,
            action: "participant.created",
            target_type: Some("participant"),
            target_id: Some(&participant.id),
            outcome: "success",
            ip_address,
            user_agent,
            details: Some(json!({ "identifier": participant.identifier })),
        },
    )
    .await;

    Ok(participant)
}

pub async fn delete_participant(
    pool: &SqlitePool,
    actor: &AuthenticatedUser,
    participant_id: &str,
    ip_address: Option<&str>,
    user_agent: Option<&str>,
) -> AppResult<()> {
    if !actor.role.can_manage_campaigns() {
        return Err(AppError::Forbidden);
    }

    let affected = db::campaigns::delete_participant(pool, participant_id).await?;
    if affected == 0 {
        return Err(AppError::NotFound("Participant not found.".into()));
    }

    record_audit(
        pool,
        AuditInput {
            actor: Some(actor),
            actor_email_override: None,
            action: "participant.deleted",
            target_type: Some("participant"),
            target_id: Some(participant_id),
            outcome: "success",
            ip_address,
            user_agent,
            details: None,
        },
    )
    .await;

    Ok(())
}

pub async fn create_assessment_session(
    pool: &SqlitePool,
    actor: &AuthenticatedUser,
    input: CreateSessionInput,
    ip_address: Option<&str>,
    user_agent: Option<&str>,
) -> AppResult<AssessmentSession> {
    if !actor.role.can_manage_campaigns() {
        return Err(AppError::Forbidden);
    }

    let campaign = db::campaigns::find_campaign_by_id(pool, &input.campaign_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Campaign not found.".into()))?;

    if let Some(ref pid) = input.participant_id {
        if db::campaigns::find_participant_by_id(pool, pid)
            .await?
            .is_none()
        {
            return Err(AppError::NotFound(
                "Selected participant does not exist.".into(),
            ));
        }
    }

    let ttl_hours = input
        .ttl_hours
        .unwrap_or(campaign.default_session_ttl_hours)
        .clamp(1, 2160);
    let max_visits = input
        .max_visits
        .unwrap_or(campaign.default_max_visits)
        .clamp(1, 50);

    let now_dt = Utc::now();
    let session = AssessmentSession {
        id: Uuid::new_v4().to_string(),
        campaign_id: campaign.id.clone(),
        participant_id: input.participant_id,
        access_token: generate_url_token(),
        status: "pending".to_string(),
        connection_status: "idle".to_string(),
        camera_stream_status: "idle".to_string(),
        webrtc_status: "idle".to_string(),
        live_video_authorized: 0,
        live_video_authorized_at: None,
        consent_accepted_at: None,
        max_visits,
        visit_count: 0,
        expires_at: (now_dt + Duration::hours(ttl_hours)).to_rfc3339(),
        revoked_at: None,
        revoked_by: None,
        revocation_reason: None,
        first_accessed_at: None,
        last_heartbeat_at: None,
        last_seen_at: None,
        last_activity_at: Some(now_dt.to_rfc3339()),
        last_gps_at: None,
        last_latitude: None,
        last_longitude: None,
        last_accuracy_m: None,
        background_since: None,
        disconnected_at: None,
        disconnect_reason: None,
        completed_at: None,
        created_by: Some(actor.user_id.clone()),
        created_at: now_dt.to_rfc3339(),
    };

    db::sessions::create_session(pool, &session).await?;

    record_audit(
        pool,
        AuditInput {
            actor: Some(actor),
            actor_email_override: None,
            action: "session.created",
            target_type: Some("assessment_session"),
            target_id: Some(&session.id),
            outcome: "success",
            ip_address,
            user_agent,
            details: Some(json!({
                "campaign_id": session.campaign_id,
                "participant_id": session.participant_id,
                "max_visits": session.max_visits,
                "expires_at": session.expires_at
            })),
        },
    )
    .await;

    Ok(session)
}

pub async fn revoke_assessment_session(
    pool: &SqlitePool,
    event_bus: &EventBus,
    media_hub: &MediaSignalHub,
    actor: &AuthenticatedUser,
    session_id: &str,
    reason: Option<&str>,
    ip_address: Option<&str>,
    user_agent: Option<&str>,
) -> AppResult<AssessmentSession> {
    if !actor.role.can_manage_campaigns() {
        return Err(AppError::Forbidden);
    }

    let existing = db::sessions::find_by_id(pool, session_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Assessment session not found.".into()))?;

    let now_dt = Utc::now();
    let now = now_dt.to_rfc3339();
    let cleaned_reason = reason
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(240).collect::<String>());

    db::sessions::revoke_session(
        pool,
        session_id,
        &actor.user_id,
        cleaned_reason.as_deref(),
        &now,
    )
    .await?;

    media_hub.clear_session(&existing.id);

    let summary = match &cleaned_reason {
        Some(r) => format!("Session revoked by {}: {}", actor.display_name, r),
        None => format!("Session revoked by {}", actor.display_name),
    };

    let evt = AssessmentEvent {
        id: Uuid::new_v4().to_string(),
        session_id: existing.id.clone(),
        campaign_id: existing.campaign_id.clone(),
        event_type: "session_revoked".to_string(),
        summary: summary.clone(),
        metadata_json: Some(
            json!({ "revoked_by": actor.email, "reason": cleaned_reason }).to_string(),
        ),
        ip_address: ip_address.map(ToString::to_string),
        created_at: now,
    };
    db::assessments::insert_event(pool, &evt).await?;

    event_bus.publish(RealtimeEvent {
        id: evt.id,
        event_type: evt.event_type,
        campaign_id: evt.campaign_id,
        session_id: evt.session_id,
        summary,
        created_at: now_dt,
        metadata: None,
    });

    record_audit(
        pool,
        AuditInput {
            actor: Some(actor),
            actor_email_override: None,
            action: "session.revoked",
            target_type: Some("assessment_session"),
            target_id: Some(session_id),
            outcome: "success",
            ip_address,
            user_agent,
            details: Some(json!({ "reason": cleaned_reason })),
        },
    )
    .await;

    let updated = db::sessions::find_by_id(pool, session_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Assessment session not found.".into()))?;
    Ok(updated)
}

#[allow(clippy::too_many_arguments)]
pub async fn complete_assessment_session_by_admin(
    pool: &SqlitePool,
    event_bus: &EventBus,
    media_hub: &MediaSignalHub,
    actor: &AuthenticatedUser,
    session_id: &str,
    ip_address: Option<&str>,
    user_agent: Option<&str>,
) -> AppResult<AssessmentSession> {
    if !actor.role.can_manage_campaigns() {
        return Err(AppError::Forbidden);
    }

    let existing = db::sessions::find_by_id(pool, session_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Assessment session not found.".into()))?;

    if existing.status == "revoked" {
        return Err(AppError::Validation(
            "Revoked sessions cannot be marked completed.".into(),
        ));
    }

    let now_dt = Utc::now();
    let now = now_dt.to_rfc3339();

    // Notify active participant page to stop GPS/camera immediately and show completion state
    media_hub.send_to_participant(
        &existing.id,
        crate::media_relay::SignalMessage {
            kind: "session_completed".to_string(),
            payload: None,
        },
    );
    media_hub.clear_session(&existing.id);

    db::sessions::mark_completed(pool, session_id, &now).await?;
    db::assessments::update_latest_camera_stream(pool, session_id, "stopped", None, None).await?;

    let summary = format!("Assessment session completed by {}", actor.display_name);
    let evt = AssessmentEvent {
        id: Uuid::new_v4().to_string(),
        session_id: existing.id.clone(),
        campaign_id: existing.campaign_id.clone(),
        event_type: "session_completed".to_string(),
        summary: summary.clone(),
        metadata_json: Some(json!({ "completed_by": actor.email }).to_string()),
        ip_address: ip_address.map(ToString::to_string),
        created_at: now,
    };
    db::assessments::insert_event(pool, &evt).await?;

    event_bus.publish(RealtimeEvent {
        id: evt.id,
        event_type: evt.event_type,
        campaign_id: evt.campaign_id,
        session_id: evt.session_id,
        summary,
        created_at: now_dt,
        metadata: None,
    });

    record_audit(
        pool,
        AuditInput {
            actor: Some(actor),
            actor_email_override: None,
            action: "session.completed_by_admin",
            target_type: Some("assessment_session"),
            target_id: Some(session_id),
            outcome: "success",
            ip_address,
            user_agent,
            details: Some(json!({ "campaign_id": existing.campaign_id })),
        },
    )
    .await;

    let updated = db::sessions::find_by_id(pool, session_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Assessment session not found.".into()))?;
    Ok(updated)
}
