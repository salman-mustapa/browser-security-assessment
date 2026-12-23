use serde::Serialize;
use sqlx::FromRow;

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct BrowserAssessment {
    pub id: String,
    pub session_id: String,
    pub campaign_id: String,
    pub user_agent: String,
    pub browser_name: String,
    pub browser_version: Option<String>,
    pub os_name: String,
    pub os_version: Option<String>,
    pub device_category: String,
    pub screen_width: Option<i64>,
    pub screen_height: Option<i64>,
    pub viewport_width: Option<i64>,
    pub viewport_height: Option<i64>,
    pub pixel_ratio: Option<f64>,
    pub language: Option<String>,
    pub languages_json: Option<String>,
    pub timezone: Option<String>,
    pub platform: Option<String>,
    pub cookies_enabled: Option<i64>,
    pub do_not_track: Option<String>,
    pub ip_address: String,
    pub ip_network_type: String,
    pub ip_asn: Option<i64>,
    pub ip_org: Option<String>,
    pub ip_country_code: Option<String>,
    pub ip_country_name: Option<String>,
    pub ip_region: Option<String>,
    pub ip_city: Option<String>,
    pub ip_latitude: Option<f64>,
    pub ip_longitude: Option<f64>,
    pub recorded_at: String,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct GeolocationAssessment {
    pub id: String,
    pub session_id: String,
    pub campaign_id: String,
    pub api_supported: i64,
    pub initial_permission_state: String,
    pub outcome: String,
    pub source_type: String,
    pub gps_latitude: Option<f64>,
    pub gps_longitude: Option<f64>,
    pub gps_accuracy_m: Option<f64>,
    pub response_ms: Option<i64>,
    pub error_code: Option<i64>,
    pub recorded_at: String,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct CameraAssessment {
    pub id: String,
    pub session_id: String,
    pub campaign_id: String,
    pub api_supported: i64,
    pub is_secure_context: i64,
    pub device_available: Option<i64>,
    pub camera_device_count: Option<i64>,
    pub initial_permission_state: String,
    pub outcome: String,
    pub stream_status: String,
    pub stream_width: Option<i64>,
    pub stream_height: Option<i64>,
    pub response_ms: Option<i64>,
    pub error_name: Option<String>,
    pub recorded_at: String,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct AssessmentEvent {
    pub id: String,
    pub session_id: String,
    pub campaign_id: String,
    pub event_type: String,
    pub summary: String,
    pub metadata_json: Option<String>,
    pub ip_address: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct RecentActivityRow {
    pub id: String,
    pub session_id: String,
    pub campaign_id: String,
    pub campaign_name: String,
    pub participant_name: Option<String>,
    pub event_type: String,
    pub summary: String,
    pub ip_address: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct CountBucket {
    pub label: String,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct DashboardOverview {
    pub total_campaigns: i64,
    pub active_campaigns: i64,
    pub total_participants: i64,
    pub connected_sessions: i64,
    pub active_sessions: i64,
    pub completed_sessions: i64,
    pub total_assessments: i64,
    pub geo_granted: i64,
    pub geo_denied_or_dismissed: i64,
    pub camera_granted: i64,
    pub camera_denied_or_dismissed: i64,
    pub camera_streams_active: i64,
    pub browsers: Vec<CountBucket>,
    pub operating_systems: Vec<CountBucket>,
    pub device_categories: Vec<CountBucket>,
    pub geo_outcomes: Vec<CountBucket>,
    pub camera_outcomes: Vec<CountBucket>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GeoMapPoint {
    pub session_id: String,
    pub campaign_id: String,
    pub campaign_name: String,
    pub participant_name: Option<String>,
    pub source: String, // "ip_approximate" or "browser_gps"
    pub latitude: f64,
    pub longitude: f64,
    pub accuracy_m: Option<f64>,
    pub label: String,
    pub recorded_at: String,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct ExportRecord {
    pub session_id: String,
    pub campaign_name: String,
    pub participant_identifier: Option<String>,
    pub participant_name: Option<String>,
    pub department: Option<String>,
    pub session_status: String,
    pub browser_name: Option<String>,
    pub browser_version: Option<String>,
    pub os_name: Option<String>,
    pub os_version: Option<String>,
    pub device_category: Option<String>,
    pub screen_width: Option<i64>,
    pub screen_height: Option<i64>,
    pub language: Option<String>,
    pub timezone: Option<String>,
    pub ip_address: Option<String>,
    pub ip_network_type: Option<String>,
    pub ip_org: Option<String>,
    pub ip_country: Option<String>,
    pub ip_city: Option<String>,
    pub ip_latitude: Option<f64>,
    pub ip_longitude: Option<f64>,
    pub geo_api_supported: Option<i64>,
    pub geo_initial_state: Option<String>,
    pub geo_outcome: Option<String>,
    pub geo_source_type: Option<String>,
    pub gps_latitude: Option<f64>,
    pub gps_longitude: Option<f64>,
    pub gps_accuracy_m: Option<f64>,
    pub camera_api_supported: Option<i64>,
    pub camera_device_available: Option<i64>,
    pub camera_device_count: Option<i64>,
    pub camera_initial_state: Option<String>,
    pub camera_outcome: Option<String>,
    pub completed_at: Option<String>,
    pub created_at: String,
}
