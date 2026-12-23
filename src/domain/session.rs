use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use sqlx::FromRow;

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct AssessmentSession {
    pub id: String,
    pub campaign_id: String,
    pub participant_id: Option<String>,
    pub access_token: String,
    pub status: String,
    pub connection_status: String,
    pub camera_stream_status: String,
    pub webrtc_status: String,
    pub live_video_authorized: i64,
    pub live_video_authorized_at: Option<String>,
    pub consent_accepted_at: Option<String>,
    pub max_visits: i64,
    pub visit_count: i64,
    pub expires_at: String,
    pub revoked_at: Option<String>,
    pub revoked_by: Option<String>,
    pub revocation_reason: Option<String>,
    pub first_accessed_at: Option<String>,
    pub last_heartbeat_at: Option<String>,
    pub last_seen_at: Option<String>,
    pub last_activity_at: Option<String>,
    pub last_gps_at: Option<String>,
    pub last_latitude: Option<f64>,
    pub last_longitude: Option<f64>,
    pub last_accuracy_m: Option<f64>,
    pub background_since: Option<String>,
    pub disconnected_at: Option<String>,
    pub disconnect_reason: Option<String>,
    pub completed_at: Option<String>,
    pub created_by: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct SessionListItem {
    pub id: String,
    pub campaign_id: String,
    pub campaign_name: String,
    pub participant_id: Option<String>,
    pub participant_name: Option<String>,
    pub participant_identifier: Option<String>,
    pub access_token: String,
    pub status: String,
    pub connection_status: String,
    pub camera_stream_status: String,
    pub webrtc_status: String,
    pub live_video_authorized: i64,
    pub consent_accepted_at: Option<String>,
    pub max_visits: i64,
    pub visit_count: i64,
    pub expires_at: String,
    pub revoked_at: Option<String>,
    pub revocation_reason: Option<String>,
    pub first_accessed_at: Option<String>,
    pub last_heartbeat_at: Option<String>,
    pub last_seen_at: Option<String>,
    pub last_activity_at: Option<String>,
    pub last_gps_at: Option<String>,
    pub last_latitude: Option<f64>,
    pub last_longitude: Option<f64>,
    pub last_accuracy_m: Option<f64>,
    pub background_since: Option<String>,
    pub disconnected_at: Option<String>,
    pub disconnect_reason: Option<String>,
    pub completed_at: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct SessionWithResults {
    pub id: String,
    pub campaign_id: String,
    pub campaign_name: String,
    pub participant_id: Option<String>,
    pub participant_name: Option<String>,
    pub participant_identifier: Option<String>,
    pub access_token: String,
    pub status: String,
    pub connection_status: String,
    pub camera_stream_status: String,
    pub webrtc_status: String,
    pub live_video_authorized: i64,
    pub max_visits: i64,
    pub visit_count: i64,
    pub expires_at: String,
    pub first_accessed_at: Option<String>,
    pub last_heartbeat_at: Option<String>,
    pub last_seen_at: Option<String>,
    pub last_activity_at: Option<String>,
    pub last_gps_at: Option<String>,
    pub last_latitude: Option<f64>,
    pub last_longitude: Option<f64>,
    pub last_accuracy_m: Option<f64>,
    pub background_since: Option<String>,
    pub disconnected_at: Option<String>,
    pub disconnect_reason: Option<String>,
    pub completed_at: Option<String>,
    pub created_at: String,
    // Latest browser & IP network summary
    pub browser_name: Option<String>,
    pub browser_version: Option<String>,
    pub os_name: Option<String>,
    pub device_category: Option<String>,
    pub screen_width: Option<i64>,
    pub screen_height: Option<i64>,
    pub timezone: Option<String>,
    pub ip_address: Option<String>,
    pub ip_network_type: Option<String>,
    pub ip_country_name: Option<String>,
    pub ip_city: Option<String>,
    // Latest geolocation summary
    pub geo_outcome: Option<String>,
    pub gps_latitude: Option<f64>,
    pub gps_longitude: Option<f64>,
    pub gps_accuracy_m: Option<f64>,
    pub geo_updated_at: Option<String>,
    // Latest camera summary
    pub camera_outcome: Option<String>,
    pub camera_device_count: Option<i64>,
    pub camera_is_secure_context: Option<i64>,
    pub camera_stream_width: Option<i64>,
    pub camera_stream_height: Option<i64>,
}

fn is_gps_fresh(connection_status: &str, status: &str, gps_ts: Option<&str>) -> bool {
    if connection_status != "active" || matches!(status, "completed" | "expired" | "revoked") {
        return false;
    }
    let Some(ts) = gps_ts else {
        return false;
    };
    DateTime::parse_from_rfc3339(ts)
        .map(|dt| Utc::now().signed_duration_since(dt.with_timezone(&Utc)) <= Duration::seconds(60))
        .unwrap_or(false)
}

impl SessionWithResults {
    pub fn remaining_visits(&self) -> i64 {
        (self.max_visits - self.visit_count).max(0)
    }

    /// True strictly when participant is actively connected AND GPS was updated within 60s.
    /// Otherwise UI must label coordinates as "Last known location", never "LIVE".
    pub fn is_location_live(&self) -> bool {
        is_gps_fresh(
            &self.connection_status,
            &self.status,
            self.last_gps_at
                .as_deref()
                .or(self.geo_updated_at.as_deref()),
        )
    }
}

impl SessionListItem {
    pub fn remaining_visits(&self) -> i64 {
        (self.max_visits - self.visit_count).max(0)
    }

    pub fn is_location_live(&self) -> bool {
        is_gps_fresh(
            &self.connection_status,
            &self.status,
            self.last_gps_at.as_deref(),
        )
    }
}
