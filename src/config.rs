use std::env;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub app_host: String,
    pub app_port: u16,
    pub public_base_url: String,
    pub database_url: String,
    pub static_dir: PathBuf,
    pub geoip_city_db_path: Option<PathBuf>,
    pub geoip_asn_db_path: Option<PathBuf>,
    pub cookie_secure: bool,
    pub trust_proxy_headers: bool,
    pub session_ttl_hours: i64,
    pub max_failed_logins: i64,
    pub lockout_minutes: i64,
    pub bootstrap_admin_email: String,
    pub bootstrap_admin_name: String,
    pub bootstrap_admin_password: String,
    pub default_retention_days: i64,
    pub retention_interval_secs: u64,
    pub stale_after_secs: i64,
    pub disconnect_grace_secs: i64,
    pub map_tile_url: String,
    pub default_whatsapp_number: Option<String>,
    pub default_whatsapp_message: String,
}

impl AppConfig {
    pub fn from_env() -> Self {
        let app_host = env_or("APP_HOST", "0.0.0.0");
        let app_port = env::var("APP_PORT")
            .ok()
            .and_then(|v| v.parse::<u16>().ok())
            .unwrap_or(8080);

        let public_base_url = env_or("PUBLIC_BASE_URL", &format!("http://localhost:{app_port}"))
            .trim_end_matches('/')
            .to_string();

        let database_url = env_or("DATABASE_URL", "sqlite:///data/bsap.db");
        let static_dir = PathBuf::from(env_or("STATIC_DIR", "./static"));

        let geoip_city_db_path = env::var("GEOIP_CITY_DB_PATH")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from);
        let geoip_asn_db_path = env::var("GEOIP_ASN_DB_PATH")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from);

        let cookie_secure = env_bool("COOKIE_SECURE", false);
        let trust_proxy_headers = env_bool("TRUST_PROXY_HEADERS", false);
        let session_ttl_hours = env_i64("SESSION_TTL_HOURS", 12).clamp(1, 168);
        let max_failed_logins = env_i64("MAX_FAILED_LOGINS", 5).clamp(3, 20);
        let lockout_minutes = env_i64("LOCKOUT_MINUTES", 15).clamp(1, 1440);

        let bootstrap_admin_email = env_or("BOOTSTRAP_ADMIN_EMAIL", "admin@bsap.local");
        let bootstrap_admin_name = env_or("BOOTSTRAP_ADMIN_NAME", "Security Administrator");
        let bootstrap_admin_password =
            env_or("BOOTSTRAP_ADMIN_PASSWORD", "ChangeMe-StrongPass-2026!");

        let default_retention_days = env_i64("DEFAULT_RETENTION_DAYS", 90).clamp(1, 3650);
        let retention_interval_secs = env::var("RETENTION_INTERVAL_SECS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(3600)
            .max(60);

        let stale_after_secs = env_i64("SESSION_STALE_AFTER_SECS", 45).clamp(10, 300);
        let legacy_hb = env::var("SESSION_HEARTBEAT_TIMEOUT_SECS")
            .ok()
            .and_then(|v| v.parse::<i64>().ok());
        let disconnect_grace_secs = env::var("SESSION_DISCONNECT_GRACE_SECS")
            .ok()
            .and_then(|v| v.parse::<i64>().ok())
            .or(legacy_hb)
            .unwrap_or(180)
            .clamp(stale_after_secs + 5, 900);

        let map_tile_url = env_or(
            "MAP_TILE_URL",
            "https://tile.openstreetmap.org/{z}/{x}/{y}.png",
        );

        let default_whatsapp_number = env::var("DEFAULT_WHATSAPP_NUMBER")
            .ok()
            .map(|s| s.chars().filter(|c| c.is_ascii_digit()).collect::<String>())
            .filter(|s| s.len() >= 8 && s.len() <= 15);
        let default_whatsapp_message = env_or(
            "DEFAULT_WHATSAPP_MESSAGE",
            "Hello, I have completed the authorized browser security assessment.",
        );

        Self {
            app_host,
            app_port,
            public_base_url,
            database_url,
            static_dir,
            geoip_city_db_path,
            geoip_asn_db_path,
            cookie_secure,
            trust_proxy_headers,
            session_ttl_hours,
            max_failed_logins,
            lockout_minutes,
            bootstrap_admin_email,
            bootstrap_admin_name,
            bootstrap_admin_password,
            default_retention_days,
            retention_interval_secs,
            stale_after_secs,
            disconnect_grace_secs,
            map_tile_url,
            default_whatsapp_number,
            default_whatsapp_message,
        }
    }

    pub fn bind_addr(&self) -> String {
        format!("{}:{}", self.app_host, self.app_port)
    }

    pub fn cookie_name(&self) -> &'static str {
        if self.cookie_secure {
            "__Host-bsap_session"
        } else {
            "bsap_session"
        }
    }
}

fn env_or(key: &str, default: &str) -> String {
    env::var(key)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| default.to_string())
}

fn env_bool(key: &str, default: bool) -> bool {
    match env::var(key)
        .ok()
        .map(|v| v.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("1" | "true" | "yes" | "on") => true,
        Some("0" | "false" | "no" | "off") => false,
        _ => default,
    }
}

fn env_i64(key: &str, default: i64) -> i64 {
    env::var(key)
        .ok()
        .and_then(|v| v.trim().parse::<i64>().ok())
        .unwrap_or(default)
}
