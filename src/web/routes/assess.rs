use std::convert::Infallible;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::Utc;
use cookie::{Cookie, SameSite};
use futures_util::stream;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::events::RealtimeEvent;
use crate::security::rate_limit::RateLimitScope;
use crate::services::assessment::{
    get_session_recovery_state, mark_assessment_incomplete, open_assessment_session,
    record_browser_assessment, record_camera_assessment, record_camera_stream_state,
    record_consent, record_disconnect, record_geolocation_assessment, record_heartbeat,
    record_visibility_change, record_webrtc_state, record_whatsapp_opened,
    require_live_video_session, validate_session_access, BrowserPayload, CameraPayload,
    CameraStreamPayload, DisconnectPayload, GeolocationPayload, HeartbeatPayload,
    IncompletePayload, VisibilityPayload, WebRtcStatePayload,
};
use crate::state::AppState;
use crate::web::extractors::{
    extract_cookie, extract_proxy_geo_hints, extract_user_agent, is_https_request, ClientIp,
};
use crate::web::templates::{AssessmentInvalidTemplate, AssessmentPageTemplate, HtmlTemplate};

#[derive(Debug, Default, Deserialize)]
pub struct ConsentPayload {
    #[serde(default)]
    pub live_video_authorized: bool,
    pub disclosure_version: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ParticipantSignalPayload {
    pub kind: String, // "offer", "ice", "relay_active"
    pub payload: Option<Value>,
}

fn encode_uri_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

fn build_whatsapp_url(
    campaign_number: Option<&str>,
    campaign_msg: Option<&str>,
    default_number: Option<&str>,
    default_msg: &str,
) -> Option<String> {
    let number = campaign_number
        .or(default_number)
        .map(|s| s.chars().filter(|c| c.is_ascii_digit()).collect::<String>())
        .filter(|s| s.len() >= 8 && s.len() <= 15)?;

    let msg = campaign_msg
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            let trimmed = default_msg.trim();
            if campaign_number.is_none() && !trimmed.is_empty() {
                Some(trimmed)
            } else {
                None
            }
        });

    match msg {
        Some(text) => Some(format!(
            "https://wa.me/{number}?text={}",
            encode_uri_component(text)
        )),
        None => Some(format!("https://wa.me/{number}")),
    }
}

fn visit_cookie_name(session_id: &str) -> String {
    let prefix: String = session_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(8)
        .collect();
    format!("bsap_v_{prefix}")
}

fn is_non_interactive_preview_or_prefetch(headers: &HeaderMap, user_agent: &str) -> bool {
    // Detect browser speculative prefetch/prerender headers
    for name in ["sec-purpose", "purpose", "x-purpose", "x-moz"] {
        if let Some(val) = headers.get(name).and_then(|v| v.to_str().ok()) {
            let lower = val.to_ascii_lowercase();
            if lower.contains("prefetch") || lower.contains("preview") {
                return true;
            }
        }
    }

    // Detect messaging/social link-preview bots (WhatsApp, Telegram, Facebook, Slack, Discord, etc.)
    // so sharing an assessment URL never consumes a visit or arms a fake heartbeat_timeout.
    let ua = user_agent.to_ascii_lowercase();
    const PREVIEW_BOTS: &[&str] = &[
        "whatsapp/",
        "facebookexternalhit",
        "facebot",
        "telegrambot",
        "slackbot",
        "discordbot",
        "twitterbot",
        "linkedinbot",
        "skypeuripreview",
        "viber",
        "line/",
        "embedly",
        "pinterest",
        "applebot",
        "google-inspectiontool",
    ];
    PREVIEW_BOTS.iter().any(|bot| ua.contains(bot))
}

fn html_escape_attr(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn campaign_permissions_policy(geo_enabled: bool, cam_enabled: bool) -> &'static str {
    match (cam_enabled, geo_enabled) {
        (true, true) => "camera=(self), geolocation=(self), microphone=(), payment=(), usb=()",
        (true, false) => "camera=(self), geolocation=(), microphone=(), payment=(), usb=()",
        (false, true) => "camera=(), geolocation=(self), microphone=(), payment=(), usb=()",
        (false, false) => "camera=(), geolocation=(), microphone=(), payment=(), usb=()",
    }
}

pub async fn assessment_page(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Path(token): Path<String>,
) -> AppResult<Response> {
    if !state.rate_limiter.check(RateLimitScope::Assess, &ip) {
        return Err(AppError::TooManyRequests);
    }

    match validate_session_access(&state.pool, &token, false).await? {
        Ok(ctx) => {
            let ua = extract_user_agent(&headers);
            let campaign_description = ctx
                .campaign
                .description
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&ctx.campaign.authorization_notice)
                .to_string();

            // Return lightweight metadata preview for WhatsApp/messaging crawlers & prefetches
            // without burning a visit or starting an active heartbeat timer.
            if is_non_interactive_preview_or_prefetch(&headers, &ua) {
                let title = html_escape_attr(&ctx.campaign.name);
                let desc = html_escape_attr(&campaign_description);
                let html = format!(
                    "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\">\
                     <title>{title}</title>\
                     <meta name=\"robots\" content=\"noindex, nofollow, noarchive\">\
                     <meta property=\"og:title\" content=\"{title}\">\
                     <meta property=\"og:description\" content=\"{desc}\">\
                     <meta property=\"og:type\" content=\"website\">\
                     </head><body><h1>{title}</h1><p>{desc}</p></body></html>"
                );
                return Ok((
                    StatusCode::OK,
                    [
                        (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                        (header::CACHE_CONTROL, "no-store"),
                    ],
                    html,
                )
                    .into_response());
            }

            let cookie_key = visit_cookie_name(&ctx.session.id);
            let existing_visit = extract_cookie(&headers, &cookie_key);

            let opened = match open_assessment_session(
                &state.pool,
                &state.event_bus,
                &ctx,
                existing_visit.as_deref(),
                &ip,
                &ua,
            )
            .await?
            {
                Ok(v) => v,
                Err(err) => {
                    return Ok((
                        StatusCode::GONE,
                        HtmlTemplate(AssessmentInvalidTemplate {
                            title: err.title().to_string(),
                            description: err.description(),
                        }),
                    )
                        .into_response());
                }
            };

            let collect_geolocation = ctx.campaign.geolocation_enabled();
            let collect_camera_permission = ctx.campaign.camera_enabled();
            let consent_accepted = ctx.session.consent_accepted_at.is_some();
            let live_video_authorized =
                collect_camera_permission && ctx.session.live_video_authorized == 1;

            if !collect_camera_permission {
                state.media_hub.clear_session(&ctx.session.id);
                let now_iso = Utc::now().to_rfc3339();
                crate::db::sessions::mark_camera_disabled(&state.pool, &ctx.session.id, &now_iso)
                    .await?;
            }

            let whatsapp_url = build_whatsapp_url(
                ctx.campaign.whatsapp_number.as_deref(),
                ctx.campaign.whatsapp_message.as_deref(),
                state.config.default_whatsapp_number.as_deref(),
                &state.config.default_whatsapp_message,
            );

            let mut response = HtmlTemplate(AssessmentPageTemplate {
                campaign_name: ctx.campaign.name,
                campaign_description,
                authorization_notice: ctx.campaign.authorization_notice,
                participant_name: ctx.participant_name,
                token: token.clone(),
                collect_geolocation,
                collect_camera_permission,
                consent_accepted,
                live_video_authorized,
                whatsapp_url,
            })
            .into_response();

            response.headers_mut().insert(
                header::HeaderName::from_static("permissions-policy"),
                HeaderValue::from_static(campaign_permissions_policy(
                    collect_geolocation,
                    collect_camera_permission,
                )),
            );
            response.headers_mut().insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("no-store, no-cache, must-revalidate"),
            );

            if let Some(new_key) = opened.visit_key_cookie {
                let use_secure = state.config.cookie_secure
                    || is_https_request(&headers, state.config.trust_proxy_headers);
                let mut c = Cookie::build((cookie_key, new_key))
                    .path(format!("/a/{token}"))
                    .http_only(true)
                    .same_site(SameSite::Lax)
                    .max_age(cookie::time::Duration::hours(24));
                if use_secure {
                    c = c.secure(true);
                }
                if let Ok(val) = HeaderValue::from_str(&c.build().to_string()) {
                    response.headers_mut().append(header::SET_COOKIE, val);
                }
            }

            Ok(response)
        }
        Err(err) => Ok((
            StatusCode::GONE,
            HtmlTemplate(AssessmentInvalidTemplate {
                title: err.title().to_string(),
                description: err.description(),
            }),
        )
            .into_response()),
    }
}

/// Session recovery endpoint called on reload, `pageshow`, or returning from WhatsApp/another app.
pub async fn session_state(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Path(token): Path<String>,
) -> AppResult<impl IntoResponse> {
    if !state.rate_limiter.check(RateLimitScope::Admin, &ip) {
        return Err(AppError::TooManyRequests);
    }

    let whatsapp_url = match validate_session_access(&state.pool, &token, false).await? {
        Ok(ctx) => build_whatsapp_url(
            ctx.campaign.whatsapp_number.as_deref(),
            ctx.campaign.whatsapp_message.as_deref(),
            state.config.default_whatsapp_number.as_deref(),
            &state.config.default_whatsapp_message,
        ),
        Err(err) => return Err(AppError::BadRequest(err.description())),
    };

    let recovery = get_session_recovery_state(&state.pool, &token, whatsapp_url).await?;
    Ok(Json(recovery))
}

pub async fn submit_consent(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Path(token): Path<String>,
    payload: Option<Json<ConsentPayload>>,
) -> AppResult<impl IntoResponse> {
    if !state.rate_limiter.check(RateLimitScope::Assess, &ip) {
        return Err(AppError::TooManyRequests);
    }

    let body = payload.map(|Json(p)| p).unwrap_or_default();
    record_consent(
        &state.pool,
        &state.event_bus,
        &state.media_hub,
        &token,
        body.live_video_authorized,
        body.disclosure_version.as_deref(),
        &ip,
    )
    .await?;
    Ok(Json(json!({
        "status": "ok",
        "live_video_authorized": body.live_video_authorized
    })))
}

pub async fn submit_visibility(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Path(token): Path<String>,
    Json(payload): Json<VisibilityPayload>,
) -> AppResult<impl IntoResponse> {
    if !state.rate_limiter.check(RateLimitScope::Admin, &ip) {
        return Err(AppError::TooManyRequests);
    }

    let new_state =
        record_visibility_change(&state.pool, &state.event_bus, &token, &ip, payload).await?;
    Ok(Json(
        json!({ "status": "ok", "connection_status": new_state }),
    ))
}

pub async fn submit_whatsapp_opened(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Path(token): Path<String>,
) -> AppResult<impl IntoResponse> {
    if !state.rate_limiter.check(RateLimitScope::Assess, &ip) {
        return Err(AppError::TooManyRequests);
    }

    record_whatsapp_opened(&state.pool, &state.event_bus, &token, &ip).await?;
    Ok(Json(
        json!({ "status": "ok", "connection_status": "background" }),
    ))
}

pub async fn submit_browser(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Path(token): Path<String>,
    Json(payload): Json<BrowserPayload>,
) -> AppResult<impl IntoResponse> {
    if !state.rate_limiter.check(RateLimitScope::Assess, &ip) {
        return Err(AppError::TooManyRequests);
    }

    let ua = extract_user_agent(&headers);
    let proxy_geo = extract_proxy_geo_hints(&headers, state.config.trust_proxy_headers);
    let result = record_browser_assessment(
        &state.pool,
        &state.event_bus,
        &state.geoip,
        &token,
        &ua,
        &ip,
        proxy_geo,
        payload,
    )
    .await?;

    Ok(Json(json!({
        "status": "ok",
        "browser": result.browser_name,
        "os": result.os_name,
        "device_category": result.device_category
    })))
}

pub async fn submit_geolocation(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Path(token): Path<String>,
    Json(payload): Json<GeolocationPayload>,
) -> AppResult<impl IntoResponse> {
    if !state.rate_limiter.check(RateLimitScope::Admin, &ip) {
        return Err(AppError::TooManyRequests);
    }

    let result =
        record_geolocation_assessment(&state.pool, &state.event_bus, &token, &ip, payload).await?;

    Ok(Json(json!({
        "status": "ok",
        "outcome": result.outcome,
        "source_type": result.source_type,
        "recorded_at": result.recorded_at
    })))
}

pub async fn submit_camera(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Path(token): Path<String>,
    Json(payload): Json<CameraPayload>,
) -> AppResult<impl IntoResponse> {
    if !state.rate_limiter.check(RateLimitScope::Assess, &ip) {
        return Err(AppError::TooManyRequests);
    }

    let result =
        record_camera_assessment(&state.pool, &state.event_bus, &token, &ip, payload).await?;

    Ok(Json(json!({
        "status": "ok",
        "outcome": result.outcome,
        "stream_status": result.stream_status,
        "camera_device_count": result.camera_device_count
    })))
}

pub async fn submit_camera_stream(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Path(token): Path<String>,
    Json(payload): Json<CameraStreamPayload>,
) -> AppResult<impl IntoResponse> {
    if !state.rate_limiter.check(RateLimitScope::Admin, &ip) {
        return Err(AppError::TooManyRequests);
    }

    record_camera_stream_state(
        &state.pool,
        &state.event_bus,
        &state.media_hub,
        &token,
        &ip,
        payload,
    )
    .await?;
    Ok(Json(json!({ "status": "ok" })))
}

pub async fn submit_webrtc_state(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Path(token): Path<String>,
    Json(payload): Json<WebRtcStatePayload>,
) -> AppResult<impl IntoResponse> {
    if !state.rate_limiter.check(RateLimitScope::Admin, &ip) {
        return Err(AppError::TooManyRequests);
    }

    record_webrtc_state(&state.pool, &state.event_bus, &token, &ip, payload).await?;
    Ok(Json(json!({ "status": "ok" })))
}

/// Participant SSE signaling stream for explicit live camera WebRTC negotiation & stop commands.
pub async fn participant_signaling_stream(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Path(token): Path<String>,
) -> AppResult<Response> {
    if !state.rate_limiter.check(RateLimitScope::Assess, &ip) {
        return Err(AppError::TooManyRequests);
    }

    let ctx = require_live_video_session(&state.pool, &token).await?;
    let rx = state.media_hub.subscribe_participant(&ctx.session.id);

    let initial = stream::once(async {
        Ok::<Event, Infallible>(Event::default().comment("signaling-connected"))
    });
    let updates = BroadcastStream::new(rx).filter_map(|msg| match msg {
        Ok(sig) => {
            let data = serde_json::to_string(&sig).unwrap_or_else(|_| "{}".to_string());
            Some(Ok::<Event, Infallible>(
                Event::default().event("signal").data(data),
            ))
        }
        Err(_) => None,
    });

    let sse = Sse::new(initial.chain(updates)).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("keep-alive"),
    );

    let mut res = sse.into_response();
    res.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache, no-transform"),
    );
    res.headers_mut().insert(
        header::HeaderName::from_static("x-accel-buffering"),
        HeaderValue::from_static("no"),
    );
    Ok(res)
}

/// Participant sends WebRTC Offer / ICE candidate / relay fallback notice to authenticated admin dashboard.
pub async fn submit_webrtc_signal(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Path(token): Path<String>,
    Json(payload): Json<ParticipantSignalPayload>,
) -> AppResult<impl IntoResponse> {
    if !state.rate_limiter.check(RateLimitScope::Admin, &ip) {
        return Err(AppError::TooManyRequests);
    }

    let ctx = require_live_video_session(&state.pool, &token).await?;
    let kind = payload.kind.trim().to_ascii_lowercase();
    if !matches!(kind.as_str(), "offer" | "ice" | "relay_active") {
        return Err(AppError::Validation(
            "Invalid signaling message type.".into(),
        ));
    }

    state.event_bus.publish(RealtimeEvent {
        id: Uuid::new_v4().to_string(),
        event_type: "webrtc_signal".to_string(),
        campaign_id: ctx.campaign.id,
        session_id: ctx.session.id,
        summary: format!("WebRTC signaling ({kind})"),
        created_at: Utc::now(),
        metadata: Some(json!({
            "direction": "participant_to_admin",
            "kind": kind,
            "payload": payload.payload
        })),
    });

    Ok(Json(json!({ "status": "ok" })))
}

/// Ephemeral in-memory preview frame relay strictly when symmetric NAT blocks WebRTC ICE
/// AND participant has explicitly authorized live video transmission. Never written to disk/DB.
pub async fn submit_camera_frame(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Path(token): Path<String>,
    body: Bytes,
) -> AppResult<impl IntoResponse> {
    if !state.rate_limiter.check(RateLimitScope::Admin, &ip) {
        return Err(AppError::TooManyRequests);
    }

    if body.is_empty() || body.len() > 140 * 1024 {
        return Err(AppError::Validation("Invalid preview frame size.".into()));
    }

    let ctx = require_live_video_session(&state.pool, &token).await?;
    if ctx.session.camera_stream_status != "live" {
        return Err(AppError::Forbidden);
    }

    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .filter(|ct| ct.starts_with("image/jpeg") || ct.starts_with("image/webp"))
        .unwrap_or("image/jpeg")
        .to_string();

    let seq = state
        .media_hub
        .set_ephemeral_frame(&ctx.session.id, body.to_vec(), content_type);

    state.event_bus.publish(RealtimeEvent {
        id: Uuid::new_v4().to_string(),
        event_type: "camera_frame_ready".to_string(),
        campaign_id: ctx.campaign.id,
        session_id: ctx.session.id,
        summary: "Ephemeral live preview frame updated".to_string(),
        created_at: Utc::now(),
        metadata: Some(json!({ "seq": seq })),
    });

    Ok(Json(json!({ "status": "ok", "seq": seq })))
}

pub async fn submit_heartbeat(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Path(token): Path<String>,
    payload: Option<Json<HeartbeatPayload>>,
) -> AppResult<impl IntoResponse> {
    if !state.rate_limiter.check(RateLimitScope::Admin, &ip) {
        return Err(AppError::TooManyRequests);
    }

    let body = payload.map(|Json(p)| p).unwrap_or_default();
    let updated = record_heartbeat(&state.pool, &state.event_bus, &token, &ip, body).await?;
    Ok(Json(json!({
        "status": updated.status,
        "connection_status": updated.connection_status,
        "live_video_authorized": updated.live_video_authorized == 1,
        "camera_stream_status": updated.camera_stream_status
    })))
}

pub async fn submit_disconnect(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Path(token): Path<String>,
    payload: Option<Json<DisconnectPayload>>,
) -> AppResult<impl IntoResponse> {
    if !state.rate_limiter.check(RateLimitScope::Admin, &ip) {
        return Err(AppError::TooManyRequests);
    }

    let body = payload.map(|Json(p)| p).unwrap_or_default();
    record_disconnect(
        &state.pool,
        &state.event_bus,
        &state.media_hub,
        &token,
        &ip,
        body,
    )
    .await?;
    Ok(Json(json!({ "status": "ok" })))
}

pub async fn submit_incomplete(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Path(token): Path<String>,
    Json(payload): Json<IncompletePayload>,
) -> AppResult<impl IntoResponse> {
    if !state.rate_limiter.check(RateLimitScope::Assess, &ip) {
        return Err(AppError::TooManyRequests);
    }

    mark_assessment_incomplete(
        &state.pool,
        &state.event_bus,
        &token,
        &ip,
        payload.reason.as_deref(),
    )
    .await?;
    Ok(Json(json!({ "status": "incomplete" })))
}

/// Session completion is strictly restricted to authenticated administrators/assessors
/// via `POST /sessions/{id}/complete`. Participant tokens cannot invoke completion.
pub async fn submit_complete(
    State(_state): State<AppState>,
    ClientIp(_ip): ClientIp,
    Path(_token): Path<String>,
) -> AppResult<impl IntoResponse> {
    Err::<StatusCode, AppError>(AppError::Forbidden)
}
