use axum::extract::State;
use axum::response::{IntoResponse, Redirect};

use crate::db;
use crate::error::AppResult;
use crate::state::AppState;
use crate::web::extractors::AuthUser;
use crate::web::templates::{
    ActivityFeedPartial, DashboardOverviewPartial, DashboardSessionsPartial, DashboardTemplate,
    HtmlTemplate,
};

pub async fn root_redirect() -> impl IntoResponse {
    Redirect::to("/dashboard")
}

pub async fn dashboard_page(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
) -> AppResult<impl IntoResponse> {
    let overview = db::analytics::dashboard_overview(&state.pool, None).await?;
    let recent_sessions = db::sessions::list_recent_with_results(&state.pool, 15).await?;
    let recent_activity = db::assessments::list_recent_activity(&state.pool, None, 25).await?;

    Ok(HtmlTemplate(DashboardTemplate {
        user,
        active_nav: "dashboard",
        overview,
        recent_sessions,
        recent_activity,
        map_tile_url: state.config.map_tile_url.clone(),
        public_base_url: state.config.public_base_url.clone(),
    }))
}

pub async fn overview_partial(
    State(state): State<AppState>,
    AuthUser(_user): AuthUser,
) -> AppResult<impl IntoResponse> {
    let overview = db::analytics::dashboard_overview(&state.pool, None).await?;
    Ok(HtmlTemplate(DashboardOverviewPartial { overview }))
}

pub async fn sessions_partial(
    State(state): State<AppState>,
    AuthUser(_user): AuthUser,
) -> AppResult<impl IntoResponse> {
    let recent_sessions = db::sessions::list_recent_with_results(&state.pool, 15).await?;
    Ok(HtmlTemplate(DashboardSessionsPartial { recent_sessions }))
}

pub async fn activity_partial(
    State(state): State<AppState>,
    AuthUser(_user): AuthUser,
) -> AppResult<impl IntoResponse> {
    let recent_activity = db::assessments::list_recent_activity(&state.pool, None, 25).await?;
    Ok(HtmlTemplate(ActivityFeedPartial { recent_activity }))
}
