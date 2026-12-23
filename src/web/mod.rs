pub mod extractors;
pub mod routes;
pub mod templates;

use std::time::Duration;

use axum::extract::DefaultBodyLimit;
use axum::http::StatusCode;
use axum::middleware;
use axum::routing::{get, post};
use axum::Router;
use tower_http::compression::CompressionLayer;
use tower_http::services::ServeDir;
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::TraceLayer;

use crate::security::headers::security_headers_middleware;
use crate::state::AppState;

pub fn build_router(state: AppState) -> Router {
    let static_service = ServeDir::new(&state.config.static_dir);

    // SSE streams should not have a short HTTP request timeout
    let sse_router = Router::new()
        .route("/events/stream", get(routes::sse::sse_stream))
        .route(
            "/api/assess/{token}/signaling",
            get(routes::assess::participant_signaling_stream),
        )
        .with_state(state.clone());

    // Ephemeral preview frame relay route with explicit 160 KB cap
    let frame_router = Router::new()
        .route(
            "/api/assess/{token}/camera/frame",
            post(routes::assess::submit_camera_frame),
        )
        .layer(DefaultBodyLimit::max(160 * 1024))
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            Duration::from_secs(15),
        ))
        .with_state(state.clone());

    let app_router = Router::new()
        // Healthcheck
        .route("/healthz", get(routes::health::healthz))
        // Authentication
        .route(
            "/login",
            get(routes::auth::login_page).post(routes::auth::login_submit),
        )
        .route("/logout", post(routes::auth::logout))
        // Dashboard
        .route("/", get(routes::dashboard::root_redirect))
        .route("/dashboard", get(routes::dashboard::dashboard_page))
        .route(
            "/dashboard/partials/overview",
            get(routes::dashboard::overview_partial),
        )
        .route(
            "/dashboard/partials/sessions",
            get(routes::dashboard::sessions_partial),
        )
        .route(
            "/dashboard/partials/activity",
            get(routes::dashboard::activity_partial),
        )
        // Campaigns
        .route(
            "/campaigns",
            get(routes::campaigns::list_campaigns).post(routes::campaigns::create_campaign),
        )
        .route("/campaigns/{id}", get(routes::campaigns::campaign_detail))
        .route(
            "/campaigns/{id}/edit",
            get(routes::campaigns::campaign_edit_page)
                .post(routes::campaigns::campaign_edit_submit),
        )
        .route(
            "/campaigns/{id}/delete",
            post(routes::campaigns::delete_campaign),
        )
        .route(
            "/campaigns/{id}/partials/live",
            get(routes::campaigns::campaign_live_partial),
        )
        .route(
            "/campaigns/{id}/status",
            post(routes::campaigns::update_campaign_status),
        )
        .route(
            "/campaigns/{id}/sessions",
            post(routes::sessions::create_session),
        )
        // Participants
        .route(
            "/participants",
            get(routes::participants::list_participants)
                .post(routes::participants::create_participant),
        )
        .route(
            "/participants/{id}/delete",
            post(routes::participants::delete_participant),
        )
        // Sessions & Live Authorized Camera Signaling
        .route("/sessions/{id}", get(routes::sessions::session_detail))
        .route(
            "/sessions/{id}/partials/live",
            get(routes::sessions::session_live_partial),
        )
        .route(
            "/sessions/{id}/revoke",
            post(routes::sessions::revoke_session),
        )
        .route(
            "/sessions/{id}/complete",
            post(routes::sessions::complete_session),
        )
        .route(
            "/sessions/{id}/camera/frame",
            get(routes::sessions::admin_get_camera_frame),
        )
        .route(
            "/api/sessions/{id}/webrtc/request",
            post(routes::sessions::admin_request_webrtc),
        )
        .route(
            "/api/sessions/{id}/webrtc/signal",
            post(routes::sessions::admin_send_webrtc_signal),
        )
        .route(
            "/api/sessions/{id}/webrtc/stop",
            post(routes::sessions::admin_stop_webrtc_stream),
        )
        // Analytics & Exports
        .route("/analytics", get(routes::reports::analytics_page))
        .route(
            "/api/analytics/overview",
            get(routes::reports::api_overview),
        )
        .route("/api/analytics/geo", get(routes::reports::api_geo_points))
        .route("/reports/export.csv", get(routes::reports::export_csv))
        .route("/reports/export.json", get(routes::reports::export_json))
        // Account Profile & Password Management
        .route("/profile", get(routes::profile::profile_page))
        .route("/profile/info", post(routes::profile::update_profile))
        .route("/profile/password", post(routes::profile::change_password))
        // Admin RBAC Routes
        .route(
            "/admin/users",
            get(routes::admin::users_page).post(routes::admin::create_user),
        )
        .route("/admin/users/{id}/update", post(routes::admin::update_user))
        .route("/admin/settings", get(routes::admin::settings_page))
        .route(
            "/admin/settings/retention",
            post(routes::admin::update_retention_settings),
        )
        .route(
            "/admin/settings/run-retention",
            post(routes::admin::run_retention_now),
        )
        .route("/admin/audit-logs", get(routes::admin::audit_logs_page))
        // Public Authorized Assessment Module
        .route("/a/{token}", get(routes::assess::assessment_page))
        .route(
            "/api/assess/{token}/state",
            get(routes::assess::session_state),
        )
        .route(
            "/api/assess/{token}/consent",
            post(routes::assess::submit_consent),
        )
        .route(
            "/api/assess/{token}/visibility",
            post(routes::assess::submit_visibility),
        )
        .route(
            "/api/assess/{token}/whatsapp-opened",
            post(routes::assess::submit_whatsapp_opened),
        )
        .route(
            "/api/assess/{token}/browser",
            post(routes::assess::submit_browser),
        )
        .route(
            "/api/assess/{token}/geolocation",
            post(routes::assess::submit_geolocation),
        )
        .route(
            "/api/assess/{token}/camera",
            post(routes::assess::submit_camera),
        )
        .route(
            "/api/assess/{token}/camera/stream",
            post(routes::assess::submit_camera_stream),
        )
        .route(
            "/api/assess/{token}/webrtc/signal",
            post(routes::assess::submit_webrtc_signal),
        )
        .route(
            "/api/assess/{token}/webrtc/state",
            post(routes::assess::submit_webrtc_state),
        )
        .route(
            "/api/assess/{token}/heartbeat",
            post(routes::assess::submit_heartbeat),
        )
        .route(
            "/api/assess/{token}/disconnect",
            post(routes::assess::submit_disconnect),
        )
        .route(
            "/api/assess/{token}/incomplete",
            post(routes::assess::submit_incomplete),
        )
        .route(
            "/api/assess/{token}/complete",
            post(routes::assess::submit_complete),
        )
        // Vendored & compiled static assets
        .nest_service("/static", static_service)
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            Duration::from_secs(30),
        ))
        .layer(CompressionLayer::new())
        .with_state(state.clone());

    Router::new()
        .merge(sse_router)
        .merge(frame_router)
        .merge(app_router.layer(DefaultBodyLimit::max(64 * 1024)))
        .layer(middleware::from_fn_with_state(
            state,
            security_headers_middleware,
        ))
        .layer(TraceLayer::new_for_http())
}
