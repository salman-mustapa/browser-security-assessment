use askama::Template;
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::domain::assessment::{
    AssessmentEvent, BrowserAssessment, CameraAssessment, DashboardOverview, GeolocationAssessment,
    RecentActivityRow,
};
use crate::domain::audit::AuditLog;
use crate::domain::campaign::{Campaign, CampaignWithStats, Participant, ParticipantWithStats};
use crate::domain::session::{SessionListItem, SessionWithResults};
use crate::domain::user::{AuthenticatedUser, User};

pub struct HtmlTemplate<T>(pub T);

impl<T: Template> IntoResponse for HtmlTemplate<T> {
    fn into_response(self) -> Response {
        match self.0.render() {
            Ok(html) => (
                StatusCode::OK,
                [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
                html,
            )
                .into_response(),
            Err(err) => {
                tracing::error!(error = %err, "Failed to render Askama template");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Template rendering error",
                )
                    .into_response()
            }
        }
    }
}

mod filters {
    use chrono::{DateTime, FixedOffset};

    pub fn short_ts(iso: &str) -> askama::Result<String> {
        // Format in Asia/Makassar (WITA, UTC+08:00) for clear local operational reading
        if let Ok(dt) = DateTime::parse_from_rfc3339(iso) {
            if let Some(wita) = FixedOffset::east_opt(8 * 3600) {
                return Ok(dt
                    .with_timezone(&wita)
                    .format("%d %b %Y %H:%M:%S WITA")
                    .to_string());
            }
        }
        if iso.len() >= 19 {
            Ok(format!("{} WITA", &iso[..19].replace('T', " ")))
        } else {
            Ok(iso.to_string())
        }
    }

    pub fn opt_short_ts(iso: &Option<String>) -> askama::Result<String> {
        match iso.as_deref() {
            Some(s) => short_ts(s),
            None => Ok("—".to_string()),
        }
    }

    pub fn pct(part: &i64, total: &i64) -> askama::Result<i64> {
        if *total <= 0 {
            Ok(0)
        } else {
            Ok(((*part as f64 / *total as f64) * 100.0).round() as i64)
        }
    }
}

#[derive(Template)]
#[template(path = "auth/login.html")]
pub struct LoginTemplate {
    pub error: Option<String>,
    pub email: String,
}

#[derive(Template)]
#[template(path = "dashboard/index.html")]
pub struct DashboardTemplate {
    pub user: AuthenticatedUser,
    pub active_nav: &'static str,
    pub overview: DashboardOverview,
    pub recent_sessions: Vec<SessionWithResults>,
    pub recent_activity: Vec<RecentActivityRow>,
    pub map_tile_url: String,
    pub public_base_url: String,
}

#[derive(Template)]
#[template(path = "dashboard/partials/overview.html")]
pub struct DashboardOverviewPartial {
    pub overview: DashboardOverview,
}

#[derive(Template)]
#[template(path = "dashboard/partials/sessions_table.html")]
pub struct DashboardSessionsPartial {
    pub recent_sessions: Vec<SessionWithResults>,
}

#[derive(Template)]
#[template(path = "dashboard/partials/activity_feed.html")]
pub struct ActivityFeedPartial {
    pub recent_activity: Vec<RecentActivityRow>,
}

#[derive(Template)]
#[template(path = "campaigns/list.html")]
pub struct CampaignsListTemplate {
    pub user: AuthenticatedUser,
    pub active_nav: &'static str,
    pub campaigns: Vec<CampaignWithStats>,
    pub search_query: String,
    pub status_filter: String,
    pub global_retention_days: i64,
    pub flash_error: Option<String>,
}

#[derive(Template)]
#[template(path = "campaigns/detail.html")]
pub struct CampaignDetailTemplate {
    pub user: AuthenticatedUser,
    pub active_nav: &'static str,
    pub campaign: Campaign,
    pub overview: DashboardOverview,
    pub sessions: Vec<SessionWithResults>,
    pub participants: Vec<Participant>,
    pub recent_activity: Vec<RecentActivityRow>,
    pub global_retention_days: i64,
    pub public_base_url: String,
    pub map_tile_url: String,
    pub flash_error: Option<String>,
}

#[derive(Template)]
#[template(path = "campaigns/edit.html")]
pub struct CampaignEditTemplate {
    pub user: AuthenticatedUser,
    pub active_nav: &'static str,
    pub campaign: Campaign,
    pub global_retention_days: i64,
    pub flash_error: Option<String>,
}

#[derive(Template)]
#[template(path = "campaigns/partials/live.html")]
pub struct CampaignLivePartial {
    pub user: AuthenticatedUser,
    pub campaign: Campaign,
    pub overview: DashboardOverview,
    pub sessions: Vec<SessionWithResults>,
}

#[derive(Template)]
#[template(path = "participants/list.html")]
pub struct ParticipantsListTemplate {
    pub user: AuthenticatedUser,
    pub active_nav: &'static str,
    pub participants: Vec<ParticipantWithStats>,
    pub flash_error: Option<String>,
}

#[derive(Template)]
#[template(path = "sessions/detail.html")]
pub struct SessionDetailTemplate {
    pub user: AuthenticatedUser,
    pub active_nav: &'static str,
    pub session: SessionListItem,
    pub browser: Option<BrowserAssessment>,
    pub geolocation: Option<GeolocationAssessment>,
    pub geo_history: Vec<GeolocationAssessment>,
    pub camera: Option<CameraAssessment>,
    pub timeline: Vec<AssessmentEvent>,
    pub public_base_url: String,
    pub map_tile_url: String,
}

#[derive(Template)]
#[template(path = "sessions/partials/live.html")]
pub struct SessionLivePartial {
    pub user: AuthenticatedUser,
    pub session: SessionListItem,
    pub browser: Option<BrowserAssessment>,
    pub geolocation: Option<GeolocationAssessment>,
    pub geo_history: Vec<GeolocationAssessment>,
    pub camera: Option<CameraAssessment>,
    pub timeline: Vec<AssessmentEvent>,
}

#[derive(Template)]
#[template(path = "reports/analytics.html")]
pub struct AnalyticsTemplate {
    pub user: AuthenticatedUser,
    pub active_nav: &'static str,
    pub campaigns: Vec<CampaignWithStats>,
    pub selected_campaign_id: String,
    pub overview: DashboardOverview,
    pub map_tile_url: String,
}

#[derive(Template)]
#[template(path = "assess/page.html")]
pub struct AssessmentPageTemplate {
    pub campaign_name: String,
    pub campaign_description: String,
    pub authorization_notice: String,
    pub participant_name: Option<String>,
    pub token: String,
    pub collect_geolocation: bool,
    pub collect_camera_permission: bool,
    pub consent_accepted: bool,
    pub live_video_authorized: bool,
    pub whatsapp_url: Option<String>,
}

#[derive(Template)]
#[template(path = "assess/invalid.html")]
pub struct AssessmentInvalidTemplate {
    pub title: String,
    pub description: String,
}

#[derive(Template)]
#[template(path = "admin/users.html")]
pub struct AdminUsersTemplate {
    pub user: AuthenticatedUser,
    pub active_nav: &'static str,
    pub users: Vec<User>,
    pub flash_error: Option<String>,
    pub flash_success: Option<String>,
}

#[derive(Template)]
#[template(path = "admin/settings.html")]
pub struct AdminSettingsTemplate {
    pub user: AuthenticatedUser,
    pub active_nav: &'static str,
    pub default_retention_days: i64,
    pub cookie_secure: bool,
    pub trust_proxy_headers: bool,
    pub geoip_loaded: bool,
    pub flash_message: Option<String>,
}

#[derive(Template)]
#[template(path = "admin/audit_logs.html")]
pub struct AdminAuditLogsTemplate {
    pub user: AuthenticatedUser,
    pub active_nav: &'static str,
    pub logs: Vec<AuditLog>,
}

#[derive(Template)]
#[template(path = "profile/index.html")]
pub struct ProfileTemplate {
    pub user: AuthenticatedUser,
    pub active_nav: &'static str,
    pub flash_error: Option<String>,
    pub flash_success: Option<String>,
}
