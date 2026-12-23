use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::{Form, Json};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::db;
use crate::domain::assessment::AssessmentEvent;
use crate::error::{AppError, AppResult};
use crate::events::RealtimeEvent;
use crate::media_relay::SignalMessage;
use crate::security::csrf::verify_csrf;
use crate::services;
use crate::services::campaign::CreateSessionInput;
use crate::state::AppState;
use crate::web::extractors::{extract_user_agent, AuthUser, ClientIp};
use crate::web::templates::{HtmlTemplate, SessionDetailTemplate, SessionLivePartial};

#[derive(Debug, Deserialize)]
pub struct CreateSessionForm {
    pub _csrf: Option<String>,
    pub participant_id: Option<String>,
    pub ttl_hours: Option<String>,
    pub max_visits: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RevokeSessionForm {
    pub _csrf: Option<String>,
    pub reason: Option<String>,
    pub redirect_to: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CompleteSessionForm {
    pub _csrf: Option<String>,
    pub redirect_to: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct AdminSignalPayload {
    pub kind: String, // "answer", "ice"
    pub payload: Option<Value>,
}

pub async fn create_session(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Path(campaign_id): Path<String>,
    Form(form): Form<CreateSessionForm>,
) -> AppResult<Response> {
    verify_csrf(&user.csrf_token, &headers, form._csrf.as_deref())?;
    let ua = extract_user_agent(&headers);

    let participant_id = form
        .participant_id
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let ttl_hours = form
        .ttl_hours
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|s| s.parse::<i64>().ok());
    let max_visits = form
        .max_visits
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|s| s.parse::<i64>().ok());

    services::campaign::create_assessment_session(
        &state.pool,
        &user,
        CreateSessionInput {
            campaign_id: campaign_id.clone(),
            participant_id,
            ttl_hours,
            max_visits,
        },
        Some(&ip),
        Some(&ua),
    )
    .await?;

    Ok(Redirect::to(&format!("/campaigns/{campaign_id}")).into_response())
}

pub async fn session_detail(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(session_id): Path<String>,
) -> AppResult<impl IntoResponse> {
    let session = db::sessions::find_detail_by_id(&state.pool, &session_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Assessment session not found.".into()))?;

    let browser = db::assessments::latest_browser_for_session(&state.pool, &session_id).await?;
    let geolocation = db::assessments::latest_geo_for_session(&state.pool, &session_id).await?;
    let geo_history =
        db::assessments::list_geo_history_for_session(&state.pool, &session_id, 25).await?;
    let camera = db::assessments::latest_camera_for_session(&state.pool, &session_id).await?;
    let timeline = db::assessments::list_session_events(&state.pool, &session_id).await?;

    Ok(HtmlTemplate(SessionDetailTemplate {
        user,
        active_nav: "campaigns",
        session,
        browser,
        geolocation,
        geo_history,
        camera,
        timeline,
        public_base_url: state.config.public_base_url.clone(),
        map_tile_url: state.config.map_tile_url.clone(),
    }))
}

pub async fn session_live_partial(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(session_id): Path<String>,
) -> AppResult<impl IntoResponse> {
    let session = db::sessions::find_detail_by_id(&state.pool, &session_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Assessment session not found.".into()))?;

    let browser = db::assessments::latest_browser_for_session(&state.pool, &session_id).await?;
    let geolocation = db::assessments::latest_geo_for_session(&state.pool, &session_id).await?;
    let geo_history =
        db::assessments::list_geo_history_for_session(&state.pool, &session_id, 25).await?;
    let camera = db::assessments::latest_camera_for_session(&state.pool, &session_id).await?;
    let timeline = db::assessments::list_session_events(&state.pool, &session_id).await?;

    Ok(HtmlTemplate(SessionLivePartial {
        user,
        session,
        browser,
        geolocation,
        geo_history,
        camera,
        timeline,
    }))
}

pub async fn revoke_session(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Path(session_id): Path<String>,
    Form(form): Form<RevokeSessionForm>,
) -> AppResult<Response> {
    verify_csrf(&user.csrf_token, &headers, form._csrf.as_deref())?;
    let ua = extract_user_agent(&headers);

    let updated = services::campaign::revoke_assessment_session(
        &state.pool,
        &state.event_bus,
        &state.media_hub,
        &user,
        &session_id,
        form.reason.as_deref(),
        Some(&ip),
        Some(&ua),
    )
    .await?;

    let target = form
        .redirect_to
        .filter(|p| p.starts_with('/') && !p.starts_with("//") && !p.contains('\\'))
        .unwrap_or_else(|| format!("/campaigns/{}", updated.campaign_id));

    Ok(Redirect::to(&target).into_response())
}

pub async fn complete_session(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Path(session_id): Path<String>,
    Form(form): Form<CompleteSessionForm>,
) -> AppResult<Response> {
    verify_csrf(&user.csrf_token, &headers, form._csrf.as_deref())?;
    let ua = extract_user_agent(&headers);

    let updated = services::campaign::complete_assessment_session_by_admin(
        &state.pool,
        &state.event_bus,
        &state.media_hub,
        &user,
        &session_id,
        Some(&ip),
        Some(&ua),
    )
    .await?;

    let target = form
        .redirect_to
        .filter(|p| p.starts_with('/') && !p.starts_with("//") && !p.contains('\\'))
        .unwrap_or_else(|| format!("/sessions/{}", updated.id));

    Ok(Redirect::to(&target).into_response())
}

/// Admin requests live video preview for a session that explicitly authorized live video transmission.
pub async fn admin_request_webrtc(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    headers: HeaderMap,
    Path(session_id): Path<String>,
) -> AppResult<impl IntoResponse> {
    verify_csrf(&user.csrf_token, &headers, None)?;

    let session = db::sessions::find_by_id(&state.pool, &session_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Session not found.".into()))?;

    if session.live_video_authorized != 1
        || !matches!(
            session.connection_status.as_str(),
            "active" | "background" | "stale"
        )
    {
        return Err(AppError::Forbidden);
    }

    state.media_hub.send_to_participant(
        &session.id,
        SignalMessage {
            kind: "viewer_ready".to_string(),
            payload: None,
        },
    );

    Ok(Json(json!({ "status": "signaling_requested" })))
}

/// Admin sends WebRTC Answer or ICE candidate to the participant.
pub async fn admin_send_webrtc_signal(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    headers: HeaderMap,
    Path(session_id): Path<String>,
    Json(body): Json<AdminSignalPayload>,
) -> AppResult<impl IntoResponse> {
    verify_csrf(&user.csrf_token, &headers, None)?;

    let session = db::sessions::find_by_id(&state.pool, &session_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Session not found.".into()))?;

    if session.live_video_authorized != 1 {
        return Err(AppError::Forbidden);
    }

    let kind = body.kind.trim().to_ascii_lowercase();
    if !matches!(kind.as_str(), "answer" | "ice") {
        return Err(AppError::Validation("Invalid admin signaling kind.".into()));
    }

    state.media_hub.send_to_participant(
        &session.id,
        SignalMessage {
            kind,
            payload: body.payload,
        },
    );

    Ok(Json(json!({ "status": "ok" })))
}

/// Admin explicitly stops the live camera stream on an active session.
pub async fn admin_stop_webrtc_stream(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Path(session_id): Path<String>,
) -> AppResult<impl IntoResponse> {
    if !user.role.can_manage_campaigns() {
        return Err(AppError::Forbidden);
    }
    verify_csrf(&user.csrf_token, &headers, None)?;

    let session = db::sessions::find_by_id(&state.pool, &session_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Session not found.".into()))?;

    let now_dt = Utc::now();
    let now = now_dt.to_rfc3339();

    state.media_hub.clear_session(&session.id);
    db::sessions::update_camera_stream_status(&state.pool, &session.id, "stopped", &now).await?;
    db::assessments::update_latest_camera_stream(&state.pool, &session.id, "stopped", None, None)
        .await?;

    let summary = format!(
        "Camera stream stopped by administrator ({})",
        user.display_name
    );
    let evt = AssessmentEvent {
        id: Uuid::new_v4().to_string(),
        session_id: session.id.clone(),
        campaign_id: session.campaign_id.clone(),
        event_type: "camera_stream_stopped".to_string(),
        summary: summary.clone(),
        metadata_json: Some(json!({ "reason": "admin_stopped", "by": user.email }).to_string()),
        ip_address: Some(ip),
        created_at: now,
    };
    db::assessments::insert_event(&state.pool, &evt).await?;
    state.event_bus.publish(RealtimeEvent {
        id: evt.id,
        event_type: evt.event_type,
        campaign_id: evt.campaign_id,
        session_id: evt.session_id,
        summary,
        created_at: now_dt,
        metadata: None,
    });

    Ok(Json(json!({ "status": "stopped" })))
}

/// Serves the latest ephemeral in-memory preview frame to an authenticated admin
/// strictly when participant live video transmission is authorized and active.
pub async fn admin_get_camera_frame(
    State(state): State<AppState>,
    AuthUser(_user): AuthUser,
    Path(session_id): Path<String>,
) -> AppResult<Response> {
    let session = db::sessions::find_by_id(&state.pool, &session_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Session not found.".into()))?;

    if session.live_video_authorized != 1
        || session.camera_stream_status != "live"
        || !matches!(session.connection_status.as_str(), "active" | "background")
    {
        return Ok(StatusCode::NO_CONTENT.into_response());
    }

    let Some(frame) = state.media_hub.get_ephemeral_frame(&session.id) else {
        return Ok(StatusCode::NO_CONTENT.into_response());
    };

    let mut res = (StatusCode::OK, frame.bytes).into_response();
    if let Ok(ct) = HeaderValue::from_str(&frame.content_type) {
        res.headers_mut().insert(header::CONTENT_TYPE, ct);
    }
    res.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store, no-cache, must-revalidate"),
    );
    Ok(res)
}
