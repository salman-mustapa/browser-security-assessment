use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::SqlitePool;
use uuid::Uuid;

use crate::db;
use crate::db::sessions::VisitAcquisition;
use crate::domain::assessment::{
    AssessmentEvent, BrowserAssessment, CameraAssessment, GeolocationAssessment,
};
use crate::domain::campaign::Campaign;
use crate::domain::session::AssessmentSession;
use crate::error::{AppError, AppResult};
use crate::events::{EventBus, RealtimeEvent};
use crate::media_relay::MediaSignalHub;
use crate::security::tokens::generate_hex_token;
use crate::services::geoip::GeoIpService;
use crate::services::ua_parser::parse_user_agent;
use crate::web::extractors::ProxyGeoHints;

#[derive(Debug, Clone)]
pub enum SessionAccessError {
    NotFound,
    CampaignInactive(String),
    Revoked,
    Expired,
    VisitLimitReached,
    Completed,
}

impl SessionAccessError {
    pub fn title(&self) -> &'static str {
        match self {
            Self::NotFound => "Assessment Link Not Found",
            Self::CampaignInactive(_) => "Campaign Not Currently Active",
            Self::Revoked => "Assessment Session Revoked",
            Self::Expired => "Assessment Session Expired",
            Self::VisitLimitReached => "Session Visit Limit Reached",
            Self::Completed => "Assessment Already Completed",
        }
    }

    pub fn description(&self) -> String {
        match self {
            Self::NotFound => "This assessment URL is invalid or no longer exists.".into(),
            Self::CampaignInactive(status) => {
                format!("This security assessment campaign is currently in '{status}' state.")
            }
            Self::Revoked => "An administrator has revoked this assessment session.".into(),
            Self::Expired => {
                "This assessment link has passed its configured expiration time.".into()
            }
            Self::VisitLimitReached => {
                "This assessment link has reached its maximum permitted number of accesses.".into()
            }
            Self::Completed => {
                "Thank you. This authorized browser security assessment has already been completed."
                    .into()
            }
        }
    }
}

pub struct ActiveAssessmentContext {
    pub campaign: Campaign,
    pub session: AssessmentSession,
    pub participant_name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct BrowserPayload {
    pub screen_width: Option<i64>,
    pub screen_height: Option<i64>,
    pub viewport_width: Option<i64>,
    pub viewport_height: Option<i64>,
    pub pixel_ratio: Option<f64>,
    pub language: Option<String>,
    pub languages: Option<Vec<String>>,
    pub timezone: Option<String>,
    pub platform: Option<String>,
    pub cookies_enabled: Option<bool>,
    pub do_not_track: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct GeolocationPayload {
    pub api_supported: bool,
    pub initial_permission_state: String,
    pub outcome: String,
    #[serde(default)]
    pub is_update: bool,
    pub gps_latitude: Option<f64>,
    pub gps_longitude: Option<f64>,
    pub gps_accuracy_m: Option<f64>,
    pub response_ms: Option<i64>,
    pub error_code: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct CameraPayload {
    pub api_supported: bool,
    pub is_secure_context: bool,
    pub device_available: Option<bool>,
    pub camera_device_count: Option<i64>,
    pub initial_permission_state: String,
    pub outcome: String,
    pub stream_status: Option<String>,
    pub stream_width: Option<i64>,
    pub stream_height: Option<i64>,
    pub response_ms: Option<i64>,
    pub error_name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CameraStreamPayload {
    pub status: String, // "live" (or legacy "active"), "paused", "reconnecting", "unavailable" (or legacy "error"), "stopped", "idle"
    pub stream_width: Option<i64>,
    pub stream_height: Option<i64>,
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct VisibilityPayload {
    pub state: String, // "visible" | "hidden"
    pub reason: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct HeartbeatPayload {
    pub visibility: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct DisconnectPayload {
    pub reason: Option<String>,
    #[serde(default)]
    pub persisted: bool,
}

#[derive(Debug, Deserialize)]
pub struct WebRtcStatePayload {
    pub status: String,
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct IncompletePayload {
    pub reason: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SessionRecoveryState {
    pub status: String,
    pub connection_status: String,
    pub consent_accepted: bool,
    pub live_video_authorized: bool,
    pub camera_stream_status: String,
    pub webrtc_status: String,
    pub last_seen_at: Option<String>,
    pub last_gps_at: Option<String>,
    pub last_latitude: Option<f64>,
    pub last_longitude: Option<f64>,
    pub last_accuracy_m: Option<f64>,
    pub expires_at: String,
    pub whatsapp_url: Option<String>,
}

pub async fn validate_session_access(
    pool: &SqlitePool,
    token: &str,
    check_visit_limit: bool,
) -> AppResult<Result<ActiveAssessmentContext, SessionAccessError>> {
    let Some(session) = db::sessions::find_by_token(pool, token).await? else {
        return Ok(Err(SessionAccessError::NotFound));
    };

    let Some(campaign) = db::campaigns::find_campaign_by_id(pool, &session.campaign_id).await?
    else {
        return Ok(Err(SessionAccessError::NotFound));
    };

    if session.status == "revoked" || session.revoked_at.is_some() {
        return Ok(Err(SessionAccessError::Revoked));
    }

    if session.status == "completed" {
        return Ok(Err(SessionAccessError::Completed));
    }

    let now = Utc::now();
    let is_expired = session.status == "expired"
        || DateTime::parse_from_rfc3339(&session.expires_at)
            .map(|dt| dt.with_timezone(&Utc) <= now)
            .unwrap_or(true);

    if is_expired {
        if session.status != "expired" {
            let _ = db::sessions::expire_overdue_sessions(pool, &now.to_rfc3339()).await;
        }
        return Ok(Err(SessionAccessError::Expired));
    }

    if !campaign.is_active() {
        return Ok(Err(SessionAccessError::CampaignInactive(
            campaign.status.clone(),
        )));
    }

    if check_visit_limit && session.visit_count >= session.max_visits {
        return Ok(Err(SessionAccessError::VisitLimitReached));
    }

    let participant_name = if let Some(ref pid) = session.participant_id {
        db::campaigns::find_participant_by_id(pool, pid)
            .await?
            .map(|p| p.display_name)
    } else {
        None
    };

    Ok(Ok(ActiveAssessmentContext {
        campaign,
        session,
        participant_name,
    }))
}

pub struct OpenedVisit {
    pub visit_key_cookie: Option<String>,
    pub visit_count: i64,
    pub is_new_visit: bool,
}

/// Atomically acquires a distinct visit for the assessment page:
/// - Reuses an existing visit cookie on page reloads without incrementing `visit_count`.
/// - Atomically checks and increments `visit_count < max_visits` under concurrent requests.
pub async fn open_assessment_session(
    pool: &SqlitePool,
    event_bus: &EventBus,
    ctx: &ActiveAssessmentContext,
    existing_visit_key: Option<&str>,
    ip_address: &str,
    user_agent: &str,
) -> AppResult<Result<OpenedVisit, SessionAccessError>> {
    let now_dt = Utc::now();
    let now = now_dt.to_rfc3339();
    let new_visit_key = generate_hex_token();
    let visit_row_id = Uuid::new_v4().to_string();

    match db::sessions::acquire_distinct_visit(
        pool,
        &ctx.session.id,
        existing_visit_key,
        &new_visit_key,
        &visit_row_id,
        ip_address,
        user_agent,
        &now,
    )
    .await?
    {
        VisitAcquisition::ReusedExisting { visit_count } => {
            if matches!(
                ctx.session.connection_status.as_str(),
                "background" | "stale" | "disconnected"
            ) {
                emit_event(
                    pool,
                    event_bus,
                    &ctx.session.id,
                    &ctx.campaign.id,
                    "session_resumed",
                    format!(
                        "Participant recovered active session via reload/return (visit {visit_count}/{})",
                        ctx.session.max_visits
                    ),
                    Some(json!({ "previous_connection_status": ctx.session.connection_status })),
                    Some(ip_address),
                    now_dt,
                )
                .await?;
            }
            Ok(Ok(OpenedVisit {
                visit_key_cookie: None,
                visit_count,
                is_new_visit: false,
            }))
        }
        VisitAcquisition::NewVisit { visit_count } => {
            let who = ctx
                .participant_name
                .as_deref()
                .unwrap_or("Unassigned participant");
            let summary = format!(
                "{who} opened assessment for '{}' (visit {}/{})",
                ctx.campaign.name, visit_count, ctx.session.max_visits
            );

            emit_event(
                pool,
                event_bus,
                &ctx.session.id,
                &ctx.campaign.id,
                "session_opened",
                summary,
                Some(json!({ "visit_number": visit_count })),
                Some(ip_address),
                now_dt,
            )
            .await?;

            Ok(Ok(OpenedVisit {
                visit_key_cookie: Some(new_visit_key),
                visit_count,
                is_new_visit: true,
            }))
        }
        VisitAcquisition::LimitExceededOrUnavailable => {
            Ok(Err(SessionAccessError::VisitLimitReached))
        }
    }
}

pub async fn get_session_recovery_state(
    pool: &SqlitePool,
    token: &str,
    whatsapp_url: Option<String>,
) -> AppResult<SessionRecoveryState> {
    let ctx = require_valid_api_session(pool, token).await?;
    Ok(SessionRecoveryState {
        status: ctx.session.status,
        connection_status: ctx.session.connection_status,
        consent_accepted: ctx.session.consent_accepted_at.is_some(),
        live_video_authorized: ctx.session.live_video_authorized == 1,
        camera_stream_status: ctx.session.camera_stream_status,
        webrtc_status: ctx.session.webrtc_status,
        last_seen_at: ctx.session.last_seen_at,
        last_gps_at: ctx.session.last_gps_at,
        last_latitude: ctx.session.last_latitude,
        last_longitude: ctx.session.last_longitude,
        last_accuracy_m: ctx.session.last_accuracy_m,
        expires_at: ctx.session.expires_at,
        whatsapp_url,
    })
}

pub async fn record_consent(
    pool: &SqlitePool,
    event_bus: &EventBus,
    media_hub: &MediaSignalHub,
    token: &str,
    live_video_authorized: bool,
    disclosure_version: Option<&str>,
    ip_address: &str,
) -> AppResult<()> {
    let ctx = require_valid_api_session(pool, token).await?;
    let now_dt = Utc::now();
    let now = now_dt.to_rfc3339();
    let allow_video = live_video_authorized && ctx.campaign.camera_enabled();
    let disc_ver = disclosure_version
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(64).collect::<String>())
        .unwrap_or_else(|| "bsap-minimal-gps-v1".to_string());
    if !allow_video {
        media_hub.clear_session(&ctx.session.id);
    }
    db::sessions::set_consent_and_live_video(pool, &ctx.session.id, allow_video, &now).await?;

    let summary = if allow_video {
        format!(
            "Disclosure ({disc_ver}) presented and live camera transmission enabled for '{}'",
            ctx.campaign.name
        )
    } else {
        format!(
            "Disclosure ({disc_ver}) initialized for '{}' (camera monitoring disabled)",
            ctx.campaign.name
        )
    };

    emit_event(
        pool,
        event_bus,
        &ctx.session.id,
        &ctx.campaign.id,
        "consent_accepted",
        summary,
        Some(json!({
            "live_video_authorized": allow_video,
            "camera_monitoring": if allow_video { "enabled" } else { "disabled" },
            "disclosure_version": disc_ver
        })),
        Some(ip_address),
        now_dt,
    )
    .await
}

pub async fn require_live_video_session(
    pool: &SqlitePool,
    token: &str,
) -> AppResult<ActiveAssessmentContext> {
    let ctx = require_valid_api_session(pool, token).await?;
    if !ctx.campaign.camera_enabled() || ctx.session.live_video_authorized != 1 {
        return Err(AppError::Forbidden);
    }
    Ok(ctx)
}

#[allow(clippy::too_many_arguments)]
pub async fn record_browser_assessment(
    pool: &SqlitePool,
    event_bus: &EventBus,
    geoip: &GeoIpService,
    token: &str,
    user_agent: &str,
    ip_address: &str,
    proxy_geo: ProxyGeoHints,
    payload: BrowserPayload,
) -> AppResult<BrowserAssessment> {
    let ctx = require_valid_api_session(pool, token).await?;
    let now_dt = Utc::now();
    let now = now_dt.to_rfc3339();
    db::sessions::touch_heartbeat(pool, &ctx.session.id, false, &now).await?;

    let clean_ua: String = user_agent.chars().take(512).collect();
    let parsed_ua = parse_user_agent(&clean_ua);
    let net_info = geoip.lookup(ip_address);

    let ip_country_code = net_info.country_code.or(proxy_geo.country_code.clone());
    let ip_country_name = net_info.country_name.or(proxy_geo.country_code);
    let ip_region = net_info.region.or(proxy_geo.region);
    let ip_city = net_info.city.or(proxy_geo.city);
    let ip_latitude = net_info.latitude.or(proxy_geo.latitude);
    let ip_longitude = net_info.longitude.or(proxy_geo.longitude);

    let row = BrowserAssessment {
        id: Uuid::new_v4().to_string(),
        session_id: ctx.session.id.clone(),
        campaign_id: ctx.campaign.id.clone(),
        user_agent: clean_ua,
        browser_name: parsed_ua.browser_name,
        browser_version: parsed_ua.browser_version,
        os_name: parsed_ua.os_name,
        os_version: parsed_ua.os_version,
        device_category: parsed_ua.device_category,
        screen_width: payload.screen_width.filter(|v| *v > 0 && *v <= 20000),
        screen_height: payload.screen_height.filter(|v| *v > 0 && *v <= 20000),
        viewport_width: payload.viewport_width.filter(|v| *v > 0 && *v <= 20000),
        viewport_height: payload.viewport_height.filter(|v| *v > 0 && *v <= 20000),
        pixel_ratio: payload
            .pixel_ratio
            .filter(|v| v.is_finite() && *v > 0.0 && *v <= 10.0),
        language: sanitize_opt_str(payload.language, 32),
        languages_json: payload.languages.map(|list| {
            let cleaned: Vec<String> = list
                .into_iter()
                .take(10)
                .map(|s| s.chars().take(32).collect())
                .collect();
            json!(cleaned).to_string()
        }),
        timezone: sanitize_opt_str(payload.timezone, 64),
        platform: sanitize_opt_str(payload.platform, 64),
        cookies_enabled: payload.cookies_enabled.map(|b| if b { 1 } else { 0 }),
        do_not_track: sanitize_opt_str(payload.do_not_track, 16),
        ip_address: ip_address.to_string(),
        ip_network_type: net_info.network_type,
        ip_asn: net_info.asn,
        ip_org: net_info.org,
        ip_country_code,
        ip_country_name,
        ip_region,
        ip_city,
        ip_latitude,
        ip_longitude,
        recorded_at: now,
    };

    db::assessments::insert_browser_assessment(pool, &row).await?;

    let summary = format!(
        "Browser assessed: {} on {} ({}) from {}",
        row.browser_name, row.os_name, row.device_category, row.ip_address
    );

    emit_event(
        pool,
        event_bus,
        &ctx.session.id,
        &ctx.campaign.id,
        "browser_collected",
        summary,
        Some(json!({
            "browser": row.browser_name,
            "os": row.os_name,
            "device": row.device_category,
            "network_type": row.ip_network_type
        })),
        Some(ip_address),
        now_dt,
    )
    .await?;

    Ok(row)
}

pub async fn record_geolocation_assessment(
    pool: &SqlitePool,
    event_bus: &EventBus,
    token: &str,
    ip_address: &str,
    payload: GeolocationPayload,
) -> AppResult<GeolocationAssessment> {
    let ctx = require_valid_api_session(pool, token).await?;
    if !ctx.campaign.geolocation_enabled() {
        return Err(AppError::BadRequest(
            "Geolocation assessment is disabled for this campaign.".into(),
        ));
    }

    let initial_state = normalize_permission_state(&payload.initial_permission_state)?;
    let outcome = normalize_geo_outcome(&payload.outcome)?;

    // Enforce strict authorization invariant: GPS coordinates are ONLY stored when explicitly granted
    let (source_type, gps_lat, gps_lon, gps_acc) = if outcome == "granted" {
        let lat = payload
            .gps_latitude
            .filter(|v| v.is_finite() && (-90.0..=90.0).contains(v))
            .ok_or_else(|| {
                AppError::Validation("Valid latitude is required when granted.".into())
            })?;
        let lon = payload
            .gps_longitude
            .filter(|v| v.is_finite() && (-180.0..=180.0).contains(v))
            .ok_or_else(|| {
                AppError::Validation("Valid longitude is required when granted.".into())
            })?;
        let acc = payload
            .gps_accuracy_m
            .filter(|v| v.is_finite() && *v >= 0.0 && *v <= 1_000_000.0);
        ("browser_gps".to_string(), Some(lat), Some(lon), acc)
    } else {
        ("none".to_string(), None, None, None)
    };

    let now_dt = Utc::now();
    let now = now_dt.to_rfc3339();
    let is_bg = ctx.session.connection_status == "background";
    db::sessions::touch_heartbeat(pool, &ctx.session.id, is_bg, &now).await?;

    let row = GeolocationAssessment {
        id: Uuid::new_v4().to_string(),
        session_id: ctx.session.id.clone(),
        campaign_id: ctx.campaign.id.clone(),
        api_supported: if payload.api_supported { 1 } else { 0 },
        initial_permission_state: initial_state.to_string(),
        outcome: outcome.to_string(),
        source_type,
        gps_latitude: gps_lat,
        gps_longitude: gps_lon,
        gps_accuracy_m: gps_acc,
        response_ms: payload.response_ms.filter(|v| *v >= 0 && *v <= 600_000),
        error_code: payload.error_code.filter(|v| (0..=10).contains(v)),
        recorded_at: now.clone(),
    };

    db::assessments::insert_geolocation_assessment(pool, &row).await?;

    if let (Some(lat), Some(lon)) = (gps_lat, gps_lon) {
        db::sessions::update_last_gps(pool, &ctx.session.id, lat, lon, gps_acc, &now).await?;
    }

    if outcome != "granted" && !payload.is_update {
        db::sessions::mark_incomplete(pool, &ctx.session.id, &now).await?;
    }

    let event_type = if payload.is_update && outcome == "granted" {
        "geolocation_updated"
    } else {
        "geolocation_permission_result"
    };

    let summary = if event_type == "geolocation_updated" {
        format!(
            "Location updated: {:.5}, {:.5} (±{:.0}m)",
            row.gps_latitude.unwrap_or_default(),
            row.gps_longitude.unwrap_or_default(),
            row.gps_accuracy_m.unwrap_or_default()
        )
    } else if outcome == "granted" {
        format!(
            "Geolocation authorized: {:.5}, {:.5} (±{:.0}m)",
            row.gps_latitude.unwrap_or_default(),
            row.gps_longitude.unwrap_or_default(),
            row.gps_accuracy_m.unwrap_or_default()
        )
    } else {
        format!(
            "Geolocation permission result: {} (initial state: {})",
            row.outcome, row.initial_permission_state
        )
    };

    emit_event(
        pool,
        event_bus,
        &ctx.session.id,
        &ctx.campaign.id,
        event_type,
        summary,
        Some(json!({
            "outcome": row.outcome,
            "initial_state": row.initial_permission_state,
            "has_gps": row.gps_latitude.is_some(),
            "accuracy_m": row.gps_accuracy_m
        })),
        Some(ip_address),
        now_dt,
    )
    .await?;

    Ok(row)
}

pub async fn record_camera_assessment(
    pool: &SqlitePool,
    event_bus: &EventBus,
    token: &str,
    ip_address: &str,
    payload: CameraPayload,
) -> AppResult<CameraAssessment> {
    let ctx = require_valid_api_session(pool, token).await?;
    if !ctx.campaign.camera_enabled() {
        return Err(AppError::BadRequest(
            "Camera permission assessment is disabled for this campaign.".into(),
        ));
    }

    let initial_state = normalize_permission_state(&payload.initial_permission_state)?;
    let outcome = normalize_camera_outcome(&payload.outcome)?;
    let stream_status = normalize_stream_status(payload.stream_status.as_deref().unwrap_or(
        if outcome == "granted" {
            "idle"
        } else {
            "unavailable"
        },
    ))?;

    let now_dt = Utc::now();
    let now = now_dt.to_rfc3339();
    db::sessions::touch_heartbeat(pool, &ctx.session.id, false, &now).await?;

    let row = CameraAssessment {
        id: Uuid::new_v4().to_string(),
        session_id: ctx.session.id.clone(),
        campaign_id: ctx.campaign.id.clone(),
        api_supported: if payload.api_supported { 1 } else { 0 },
        is_secure_context: if payload.is_secure_context { 1 } else { 0 },
        device_available: payload.device_available.map(|b| if b { 1 } else { 0 }),
        camera_device_count: payload.camera_device_count.filter(|c| (0..=32).contains(c)),
        initial_permission_state: initial_state.to_string(),
        outcome: outcome.to_string(),
        stream_status: stream_status.to_string(),
        stream_width: payload.stream_width.filter(|w| *w > 0 && *w <= 10000),
        stream_height: payload.stream_height.filter(|h| *h > 0 && *h <= 10000),
        response_ms: payload.response_ms.filter(|v| *v >= 0 && *v <= 600_000),
        error_name: sanitize_opt_str(payload.error_name, 64),
        recorded_at: now.clone(),
    };

    db::assessments::insert_camera_assessment(pool, &row).await?;
    if outcome == "granted"
        && ctx.campaign.camera_enabled()
        && ctx.session.consent_accepted_at.is_some()
        && ctx.session.live_video_authorized == 0
    {
        db::sessions::set_consent_and_live_video(pool, &ctx.session.id, true, &now).await?;
    }
    db::sessions::update_camera_stream_status(pool, &ctx.session.id, stream_status, &now).await?;

    if outcome != "granted" {
        db::sessions::mark_incomplete(pool, &ctx.session.id, &now).await?;
    }

    let summary = format!(
        "Camera permission result: {} (devices: {}, stream: {})",
        row.outcome,
        row.camera_device_count
            .map(|c| c.to_string())
            .unwrap_or_else(|| "unknown".into()),
        row.stream_status
    );

    emit_event(
        pool,
        event_bus,
        &ctx.session.id,
        &ctx.campaign.id,
        "camera_permission_result",
        summary,
        Some(json!({
            "outcome": row.outcome,
            "initial_state": row.initial_permission_state,
            "device_count": row.camera_device_count,
            "stream_status": row.stream_status
        })),
        Some(ip_address),
        now_dt,
    )
    .await?;

    Ok(row)
}

pub async fn record_camera_stream_state(
    pool: &SqlitePool,
    event_bus: &EventBus,
    media_hub: &MediaSignalHub,
    token: &str,
    ip_address: &str,
    payload: CameraStreamPayload,
) -> AppResult<()> {
    let ctx = require_valid_api_session(pool, token).await?;
    if !ctx.campaign.camera_enabled() {
        return Err(AppError::BadRequest(
            "Camera assessment is disabled for this campaign.".into(),
        ));
    }

    let stream_status = normalize_stream_status(&payload.status)?;
    let width = payload.stream_width.filter(|w| *w > 0 && *w <= 10000);
    let height = payload.stream_height.filter(|h| *h > 0 && *h <= 10000);
    let now_dt = Utc::now();
    let now = now_dt.to_rfc3339();

    if matches!(stream_status, "stopped" | "unavailable") {
        media_hub.clear_session(&ctx.session.id);
    }

    db::sessions::update_camera_stream_status(pool, &ctx.session.id, stream_status, &now).await?;
    db::assessments::update_latest_camera_stream(
        pool,
        &ctx.session.id,
        stream_status,
        width,
        height,
    )
    .await?;

    let reason_clean = payload
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let (event_type, summary) = match stream_status {
        "live" => {
            let dims = match (width, height) {
                (Some(w), Some(h)) => format!(" ({w}x{h})"),
                _ => String::new(),
            };
            ("camera_stream_started", format!("Camera stream LIVE{dims}"))
        }
        "paused" => (
            "camera_stream_paused",
            format!(
                "Camera stream PAUSED ({})",
                reason_clean.unwrap_or("tab_backgrounded")
            ),
        ),
        "reconnecting" => (
            "camera_stream_reconnecting",
            format!(
                "Camera stream RECONNECTING ({})",
                reason_clean.unwrap_or("recovering_stream")
            ),
        ),
        "unavailable" => (
            "camera_stream_unavailable",
            format!(
                "Camera stream UNAVAILABLE ({})",
                reason_clean.unwrap_or("permission_or_device_error")
            ),
        ),
        _ => (
            "camera_stream_stopped",
            format!(
                "Camera stream STOPPED ({})",
                reason_clean.unwrap_or("participant_control")
            ),
        ),
    };

    emit_event(
        pool,
        event_bus,
        &ctx.session.id,
        &ctx.campaign.id,
        event_type,
        summary,
        Some(json!({
            "stream_status": stream_status,
            "width": width,
            "height": height,
            "reason": reason_clean
        })),
        Some(ip_address),
        now_dt,
    )
    .await
}

pub async fn record_webrtc_state(
    pool: &SqlitePool,
    event_bus: &EventBus,
    token: &str,
    ip_address: &str,
    payload: WebRtcStatePayload,
) -> AppResult<()> {
    let ctx = require_valid_api_session(pool, token).await?;
    let status = normalize_webrtc_status(&payload.status)?;
    let now_dt = Utc::now();
    let now = now_dt.to_rfc3339();

    db::sessions::update_webrtc_status(pool, &ctx.session.id, status, &now).await?;
    let reason = payload
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let summary = match reason {
        Some(r) => format!("WebRTC connection state: {status} ({r})"),
        None => format!("WebRTC connection state: {status}"),
    };

    emit_event(
        pool,
        event_bus,
        &ctx.session.id,
        &ctx.campaign.id,
        "webrtc_state_changed",
        summary,
        Some(json!({ "webrtc_status": status, "reason": reason })),
        Some(ip_address),
        now_dt,
    )
    .await
}

pub async fn record_visibility_change(
    pool: &SqlitePool,
    event_bus: &EventBus,
    token: &str,
    ip_address: &str,
    payload: VisibilityPayload,
) -> AppResult<String> {
    let ctx = require_valid_api_session(pool, token).await?;
    let now_dt = Utc::now();
    let now = now_dt.to_rfc3339();
    let vis = payload.state.trim().to_ascii_lowercase();
    let reason = payload
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    match vis.as_str() {
        "hidden" => {
            let prev = ctx.session.connection_status.clone();
            db::sessions::mark_background(pool, &ctx.session.id, reason, &now).await?;
            if prev != "background" {
                let summary = match reason {
                    Some(r) => format!("Participant moved assessment tab to background ({r})"),
                    None => "Participant moved assessment tab to background".to_string(),
                };
                emit_event(
                    pool,
                    event_bus,
                    &ctx.session.id,
                    &ctx.campaign.id,
                    "session_background",
                    summary,
                    Some(json!({ "reason": reason })),
                    Some(ip_address),
                    now_dt,
                )
                .await?;
            }
            Ok("background".to_string())
        }
        "visible" => {
            let prev = ctx.session.connection_status.clone();
            db::sessions::touch_heartbeat(pool, &ctx.session.id, false, &now).await?;
            if prev != "active" {
                emit_event(
                    pool,
                    event_bus,
                    &ctx.session.id,
                    &ctx.campaign.id,
                    "session_resumed",
                    format!("Participant returned to assessment tab (recovered from {prev})"),
                    Some(json!({ "previous_state": prev })),
                    Some(ip_address),
                    now_dt,
                )
                .await?;
            }
            Ok("active".to_string())
        }
        _ => Err(AppError::Validation(
            "Visibility state must be 'visible' or 'hidden'.".into(),
        )),
    }
}

pub async fn record_whatsapp_opened(
    pool: &SqlitePool,
    event_bus: &EventBus,
    token: &str,
    ip_address: &str,
) -> AppResult<()> {
    let ctx = require_valid_api_session(pool, token).await?;
    let now_dt = Utc::now();
    let now = now_dt.to_rfc3339();

    // Opening WhatsApp in a separate tab keeps the session alive in background state
    db::sessions::mark_background(pool, &ctx.session.id, Some("whatsapp_opened"), &now).await?;

    emit_event(
        pool,
        event_bus,
        &ctx.session.id,
        &ctx.campaign.id,
        "whatsapp_opened",
        "Participant opened WhatsApp in a separate tab (session remains active in background)"
            .to_string(),
        Some(json!({ "connection_status": "background" })),
        Some(ip_address),
        now_dt,
    )
    .await
}

pub async fn record_heartbeat(
    pool: &SqlitePool,
    event_bus: &EventBus,
    token: &str,
    ip_address: &str,
    payload: HeartbeatPayload,
) -> AppResult<AssessmentSession> {
    let ctx = require_valid_api_session(pool, token).await?;
    let prev = ctx.session.connection_status.clone();
    let is_hidden = payload
        .visibility
        .as_deref()
        .map(|v| v.eq_ignore_ascii_case("hidden"))
        .unwrap_or(false);
    let now_dt = Utc::now();
    let now = now_dt.to_rfc3339();

    db::sessions::touch_heartbeat(pool, &ctx.session.id, is_hidden, &now).await?;

    if matches!(prev.as_str(), "stale" | "disconnected") {
        let target = if is_hidden { "background" } else { "active" };
        emit_event(
            pool,
            event_bus,
            &ctx.session.id,
            &ctx.campaign.id,
            "session_resumed",
            format!("Participant heartbeat resumed ({prev} → {target})"),
            Some(json!({ "previous_state": prev, "new_state": target })),
            Some(ip_address),
            now_dt,
        )
        .await?;
    }

    db::sessions::find_by_id(pool, &ctx.session.id)
        .await?
        .ok_or_else(|| AppError::NotFound("Session not found.".into()))
}

/// Handles `pagehide` beacons and explicit disconnect signals.
/// Crucially, `pagehide` alone NEVER immediately marks a session disconnected or completed:
/// it transitions the session to `background` with a grace period so app switches,
/// WhatsApp tabs, and page reloads can seamlessly recover.
pub async fn record_disconnect(
    pool: &SqlitePool,
    event_bus: &EventBus,
    media_hub: &MediaSignalHub,
    token: &str,
    ip_address: &str,
    payload: DisconnectPayload,
) -> AppResult<()> {
    let Some(session) = db::sessions::find_by_token(pool, token).await? else {
        return Ok(());
    };
    if matches!(session.status.as_str(), "completed" | "revoked" | "expired") {
        return Ok(());
    }

    let now_dt = Utc::now();
    let now = now_dt.to_rfc3339();
    let reason = payload
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("pagehide");

    if reason == "explicit_disconnect" {
        media_hub.clear_session(&session.id);
        let was_cam_live = matches!(
            session.camera_stream_status.as_str(),
            "live" | "paused" | "reconnecting"
        );
        let changed = db::sessions::mark_disconnected(pool, &session.id, reason, &now).await?;
        if changed == 0 {
            return Ok(());
        }
        if was_cam_live {
            let _ = db::assessments::update_latest_camera_stream(
                pool,
                &session.id,
                "stopped",
                None,
                None,
            )
            .await;
            emit_event(
                pool,
                event_bus,
                &session.id,
                &session.campaign_id,
                "camera_stream_stopped",
                "Camera stream stopped (explicit disconnect)".to_string(),
                Some(json!({ "reason": reason })),
                Some(ip_address),
                now_dt,
            )
            .await?;
        }
        return emit_event(
            pool,
            event_bus,
            &session.id,
            &session.campaign_id,
            "session_disconnected",
            "Participant explicitly disconnected from assessment".to_string(),
            Some(json!({ "reason": reason })),
            Some(ip_address),
            now_dt,
        )
        .await;
    }

    // `pagehide` signal: enter background + grace period; server heartbeat sweep handles true timeouts
    db::sessions::mark_background(pool, &session.id, Some("pagehide_grace_period"), &now).await?;
    emit_event(
        pool,
        event_bus,
        &session.id,
        &session.campaign_id,
        "pagehide_signal",
        format!(
            "Page lifecycle signal ({reason}, persisted={}) — awaiting recovery within grace period",
            payload.persisted
        ),
        Some(json!({ "reason": reason, "persisted": payload.persisted })),
        Some(ip_address),
        now_dt,
    )
    .await
}

pub async fn mark_assessment_incomplete(
    pool: &SqlitePool,
    event_bus: &EventBus,
    token: &str,
    ip_address: &str,
    reason: Option<&str>,
) -> AppResult<()> {
    let ctx = require_valid_api_session(pool, token).await?;
    let now_dt = Utc::now();
    let now = now_dt.to_rfc3339();
    db::sessions::mark_incomplete(pool, &ctx.session.id, &now).await?;

    let detail = reason
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Required browser permission was denied or unavailable");

    emit_event(
        pool,
        event_bus,
        &ctx.session.id,
        &ctx.campaign.id,
        "session_incomplete",
        format!("Assessment marked incomplete: {detail}"),
        Some(json!({ "reason": detail })),
        Some(ip_address),
        now_dt,
    )
    .await
}

#[allow(dead_code)]
pub async fn complete_assessment(
    pool: &SqlitePool,
    event_bus: &EventBus,
    media_hub: &MediaSignalHub,
    token: &str,
    ip_address: &str,
) -> AppResult<()> {
    let ctx = require_valid_api_session(pool, token).await?;
    let now_dt = Utc::now();
    let now = now_dt.to_rfc3339();
    let was_cam_live = matches!(
        ctx.session.camera_stream_status.as_str(),
        "live" | "paused" | "reconnecting"
    );

    media_hub.clear_session(&ctx.session.id);
    db::sessions::mark_completed(pool, &ctx.session.id, &now).await?;

    if was_cam_live {
        let _ = db::assessments::update_latest_camera_stream(
            pool,
            &ctx.session.id,
            "stopped",
            None,
            None,
        )
        .await;
        emit_event(
            pool,
            event_bus,
            &ctx.session.id,
            &ctx.campaign.id,
            "camera_stream_stopped",
            "Camera stream stopped upon assessment completion".to_string(),
            Some(json!({ "reason": "session_completed" })),
            Some(ip_address),
            now_dt,
        )
        .await?;
    }

    let summary = format!("Assessment completed for campaign '{}'", ctx.campaign.name);

    emit_event(
        pool,
        event_bus,
        &ctx.session.id,
        &ctx.campaign.id,
        "session_completed",
        summary,
        None,
        Some(ip_address),
        now_dt,
    )
    .await
}

async fn require_valid_api_session(
    pool: &SqlitePool,
    token: &str,
) -> AppResult<ActiveAssessmentContext> {
    match validate_session_access(pool, token, false).await? {
        Ok(ctx) => Ok(ctx),
        Err(SessionAccessError::NotFound) => {
            Err(AppError::NotFound("Invalid session token.".into()))
        }
        Err(err) => Err(AppError::BadRequest(err.description())),
    }
}

#[allow(clippy::too_many_arguments)]
async fn emit_event(
    pool: &SqlitePool,
    event_bus: &EventBus,
    session_id: &str,
    campaign_id: &str,
    event_type: &str,
    summary: String,
    metadata: Option<serde_json::Value>,
    ip_address: Option<&str>,
    now_dt: DateTime<Utc>,
) -> AppResult<()> {
    let now = now_dt.to_rfc3339();
    let _ = db::sessions::touch_activity(pool, session_id, &now).await;

    let evt = AssessmentEvent {
        id: Uuid::new_v4().to_string(),
        session_id: session_id.to_string(),
        campaign_id: campaign_id.to_string(),
        event_type: event_type.to_string(),
        summary: summary.clone(),
        metadata_json: metadata.as_ref().map(ToString::to_string),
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
        metadata,
    });
    Ok(())
}

fn sanitize_opt_str(input: Option<String>, max_len: usize) -> Option<String> {
    input
        .map(|s| s.trim().chars().take(max_len).collect::<String>())
        .filter(|s| !s.is_empty())
}

fn normalize_permission_state(raw: &str) -> AppResult<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "granted" => Ok("granted"),
        "prompt" => Ok("prompt"),
        "denied" => Ok("denied"),
        "unsupported" => Ok("unsupported"),
        "unknown" => Ok("unknown"),
        _ => Err(AppError::Validation(
            "Invalid initial permission state.".into(),
        )),
    }
}

fn normalize_geo_outcome(raw: &str) -> AppResult<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "granted" => Ok("granted"),
        "denied" => Ok("denied"),
        "dismissed" => Ok("dismissed"),
        "position_unavailable" => Ok("position_unavailable"),
        "timeout" => Ok("timeout"),
        "unsupported" => Ok("unsupported"),
        "skipped" => Ok("skipped"),
        _ => Err(AppError::Validation("Invalid geolocation outcome.".into())),
    }
}

fn normalize_camera_outcome(raw: &str) -> AppResult<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "granted" => Ok("granted"),
        "denied" => Ok("denied"),
        "dismissed" => Ok("dismissed"),
        "no_device" => Ok("no_device"),
        "in_use" => Ok("in_use"),
        "unsupported" => Ok("unsupported"),
        "skipped" => Ok("skipped"),
        _ => Err(AppError::Validation(
            "Invalid camera permission outcome.".into(),
        )),
    }
}

fn normalize_stream_status(raw: &str) -> AppResult<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "idle" => Ok("idle"),
        "disabled" => Ok("disabled"),
        "live" | "active" => Ok("live"),
        "paused" => Ok("paused"),
        "reconnecting" => Ok("reconnecting"),
        "unavailable" | "error" => Ok("unavailable"),
        "stopped" => Ok("stopped"),
        _ => Err(AppError::Validation("Invalid camera stream status.".into())),
    }
}

fn normalize_webrtc_status(raw: &str) -> AppResult<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "idle" => Ok("idle"),
        "disabled" => Ok("disabled"),
        "connecting" => Ok("connecting"),
        "connected" => Ok("connected"),
        "reconnecting" => Ok("reconnecting"),
        "relay_fallback" => Ok("relay_fallback"),
        "disconnected" => Ok("disconnected"),
        "failed" => Ok("failed"),
        "closed" => Ok("closed"),
        _ => Err(AppError::Validation(
            "Invalid WebRTC connection status.".into(),
        )),
    }
}
