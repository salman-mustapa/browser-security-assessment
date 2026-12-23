use axum::extract::{Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;

use crate::db;
use crate::error::AppResult;
use crate::services;
use crate::state::AppState;
use crate::web::extractors::{extract_user_agent, AuthUser, ClientIp};
use crate::web::templates::{AnalyticsTemplate, HtmlTemplate};

#[derive(Debug, Deserialize)]
pub struct CampaignFilterQuery {
    pub campaign_id: Option<String>,
    pub session_id: Option<String>,
    pub include_history: Option<bool>,
}

impl CampaignFilterQuery {
    fn clean_campaign_id(&self) -> Option<&str> {
        self.campaign_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    fn clean_session_id(&self) -> Option<&str> {
        self.session_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }
}

pub async fn analytics_page(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Query(query): Query<CampaignFilterQuery>,
) -> AppResult<impl IntoResponse> {
    let selected = query.clean_campaign_id();
    let campaigns = db::campaigns::list_campaigns_with_stats(&state.pool).await?;
    let overview = db::analytics::dashboard_overview(&state.pool, selected).await?;

    Ok(HtmlTemplate(AnalyticsTemplate {
        user,
        active_nav: "analytics",
        campaigns,
        selected_campaign_id: selected.unwrap_or_default().to_string(),
        overview,
        map_tile_url: state.config.map_tile_url.clone(),
    }))
}

pub async fn api_overview(
    State(state): State<AppState>,
    AuthUser(_user): AuthUser,
    Query(query): Query<CampaignFilterQuery>,
) -> AppResult<impl IntoResponse> {
    let overview =
        db::analytics::dashboard_overview(&state.pool, query.clean_campaign_id()).await?;
    Ok(Json(overview))
}

pub async fn api_geo_points(
    State(state): State<AppState>,
    AuthUser(_user): AuthUser,
    Query(query): Query<CampaignFilterQuery>,
) -> AppResult<impl IntoResponse> {
    let points = db::analytics::geo_map_points(
        &state.pool,
        query.clean_campaign_id(),
        query.clean_session_id(),
        query.include_history.unwrap_or(false),
    )
    .await?;
    Ok(Json(points))
}

pub async fn export_csv(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Query(query): Query<CampaignFilterQuery>,
) -> AppResult<Response> {
    let ua = extract_user_agent(&headers);
    let csv = services::export::export_csv(
        &state.pool,
        &user,
        query.clean_campaign_id(),
        Some(&ip),
        Some(&ua),
    )
    .await?;

    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"bsap-assessment-report.csv\"",
            ),
        ],
        csv,
    )
        .into_response())
}

pub async fn export_json(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Query(query): Query<CampaignFilterQuery>,
) -> AppResult<Response> {
    let ua = extract_user_agent(&headers);
    let body = services::export::export_json(
        &state.pool,
        &user,
        query.clean_campaign_id(),
        Some(&ip),
        Some(&ua),
    )
    .await?;

    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/json; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"bsap-assessment-report.json\"",
            ),
        ],
        body,
    )
        .into_response())
}
