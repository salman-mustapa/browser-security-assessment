pub mod config;
pub mod db;
pub mod domain;
pub mod error;
pub mod events;
pub mod media_relay;
pub mod security;
pub mod services;
pub mod state;
pub mod web;

use anyhow::Result;
use axum::Router;

use crate::config::AppConfig;
use crate::state::AppState;

pub async fn build_application(config: AppConfig) -> Result<(Router, AppState)> {
    let pool = db::init_pool(&config.database_url).await?;
    services::auth::bootstrap_initial_admin(&pool, &config).await?;
    let state = AppState::new(pool, config);
    let router = web::build_router(state.clone());
    Ok((router, state))
}
