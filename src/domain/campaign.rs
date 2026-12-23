use serde::{Deserialize, Serialize};
use sqlx::FromRow;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CampaignStatus {
    Draft,
    Active,
    Paused,
    Completed,
    Archived,
}

impl CampaignStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Active => "active",
            Self::Paused => "paused",
            Self::Completed => "completed",
            Self::Archived => "archived",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "draft" => Some(Self::Draft),
            "active" => Some(Self::Active),
            "paused" => Some(Self::Paused),
            "completed" => Some(Self::Completed),
            "archived" => Some(Self::Archived),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Campaign {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub description: Option<String>,
    pub status: String,
    pub authorization_notice: String,
    pub collect_geolocation: i64,
    pub collect_camera_permission: i64,
    pub default_session_ttl_hours: i64,
    pub default_max_visits: i64,
    pub retention_days: Option<i64>,
    pub whatsapp_number: Option<String>,
    pub whatsapp_message: Option<String>,
    pub archived_at: Option<String>,
    pub starts_at: Option<String>,
    pub ends_at: Option<String>,
    pub created_by: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl Campaign {
    pub fn is_active(&self) -> bool {
        self.status == "active"
    }

    pub fn geolocation_enabled(&self) -> bool {
        self.collect_geolocation == 1
    }

    pub fn camera_enabled(&self) -> bool {
        self.collect_camera_permission == 1
    }
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct CampaignWithStats {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub description: Option<String>,
    pub status: String,
    pub collect_geolocation: i64,
    pub collect_camera_permission: i64,
    pub default_session_ttl_hours: i64,
    pub default_max_visits: i64,
    pub retention_days: Option<i64>,
    pub created_at: String,
    pub total_sessions: i64,
    pub active_sessions: i64,
    pub completed_sessions: i64,
    pub revoked_sessions: i64,
    pub distinct_participants: i64,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Participant {
    pub id: String,
    pub identifier: String,
    pub display_name: String,
    pub department: Option<String>,
    pub notes: Option<String>,
    pub created_by: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct ParticipantWithStats {
    pub id: String,
    pub identifier: String,
    pub display_name: String,
    pub department: Option<String>,
    pub notes: Option<String>,
    pub created_at: String,
    pub session_count: i64,
    pub completed_count: i64,
}
