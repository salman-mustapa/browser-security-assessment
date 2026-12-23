use std::sync::Arc;

use sqlx::SqlitePool;

use crate::config::AppConfig;
use crate::events::EventBus;
use crate::media_relay::MediaSignalHub;
use crate::security::rate_limit::RateLimiter;
use crate::services::geoip::GeoIpService;

#[derive(Clone)]
pub struct AppState {
    pub pool: SqlitePool,
    pub config: Arc<AppConfig>,
    pub event_bus: EventBus,
    pub media_hub: MediaSignalHub,
    pub rate_limiter: RateLimiter,
    pub geoip: GeoIpService,
}

impl AppState {
    pub fn new(pool: SqlitePool, config: AppConfig) -> Self {
        let geoip = GeoIpService::load(
            config.geoip_city_db_path.as_deref(),
            config.geoip_asn_db_path.as_deref(),
        );
        Self {
            pool,
            config: Arc::new(config),
            event_bus: EventBus::new(256),
            media_hub: MediaSignalHub::new(),
            rate_limiter: RateLimiter::new(),
            geoip,
        }
    }
}
