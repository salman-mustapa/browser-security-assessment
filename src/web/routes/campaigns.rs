use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use serde::Deserialize;

use crate::db;
use crate::domain::campaign::CampaignStatus;
use crate::error::{AppError, AppResult};
use crate::security::csrf::verify_csrf;
use crate::services;
use crate::services::campaign::{CampaignDeleteOutcome, CreateCampaignInput, UpdateCampaignInput};
use crate::state::AppState;
use crate::web::extractors::{extract_user_agent, AuthUser, ClientIp};
use crate::web::templates::{
    CampaignDetailTemplate, CampaignEditTemplate, CampaignLivePartial, CampaignsListTemplate,
    HtmlTemplate,
};

#[derive(Debug, Default, Deserialize)]
pub struct CampaignListQuery {
    pub q: Option<String>,
    pub status: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateCampaignForm {
    pub _csrf: Option<String>,
    pub name: String,
    pub description: Option<String>,
    pub authorization_notice: String,
    pub collect_geolocation: Option<String>,
    pub collect_camera_permission: Option<String>,
    pub default_session_ttl_hours: Option<i64>,
    pub default_max_visits: Option<i64>,
    pub retention_days: Option<String>,
    pub whatsapp_number: Option<String>,
    pub whatsapp_message: Option<String>,
    pub activate_immediately: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct EditCampaignForm {
    pub _csrf: Option<String>,
    pub name: String,
    pub description: Option<String>,
    pub status: String,
    pub authorization_notice: String,
    pub collect_geolocation: Option<String>,
    pub collect_camera_permission: Option<String>,
    pub default_session_ttl_hours: Option<i64>,
    pub default_max_visits: Option<i64>,
    pub retention_days: Option<String>,
    pub whatsapp_number: Option<String>,
    pub whatsapp_message: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateStatusForm {
    pub _csrf: Option<String>,
    pub status: String,
}

#[derive(Debug, Deserialize)]
pub struct DeleteCampaignForm {
    pub _csrf: Option<String>,
    pub mode: Option<String>, // "permanent" or "archive"
}

pub async fn list_campaigns(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Query(query): Query<CampaignListQuery>,
) -> AppResult<impl IntoResponse> {
    let search_q = query.q.unwrap_or_default();
    let status_f = query.status.unwrap_or_else(|| "all".to_string());

    let campaigns =
        db::campaigns::list_campaigns_filtered(&state.pool, Some(&search_q), Some(&status_f))
            .await?;
    let global_retention_days = services::retention::get_default_retention_days(
        &state.pool,
        state.config.default_retention_days,
    )
    .await;

    Ok(HtmlTemplate(CampaignsListTemplate {
        user,
        active_nav: "campaigns",
        campaigns,
        search_query: search_q,
        status_filter: status_f,
        global_retention_days,
        flash_error: None,
    }))
}

pub async fn create_campaign(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Form(form): Form<CreateCampaignForm>,
) -> AppResult<Response> {
    verify_csrf(&user.csrf_token, &headers, form._csrf.as_deref())?;
    let ua = extract_user_agent(&headers);

    let retention_days = form
        .retention_days
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|s| s.parse::<i64>().ok());

    let input = CreateCampaignInput {
        name: form.name,
        description: form.description,
        authorization_notice: form.authorization_notice,
        collect_geolocation: form.collect_geolocation.is_some(),
        collect_camera_permission: form.collect_camera_permission.is_some(),
        default_session_ttl_hours: form.default_session_ttl_hours.unwrap_or(72),
        default_max_visits: form.default_max_visits.unwrap_or(3),
        retention_days,
        whatsapp_number: form.whatsapp_number,
        whatsapp_message: form.whatsapp_message,
        activate_immediately: form.activate_immediately.is_some(),
    };

    match services::campaign::create_campaign(&state.pool, &user, input, Some(&ip), Some(&ua)).await
    {
        Ok(campaign) => Ok(Redirect::to(&format!("/campaigns/{}", campaign.id)).into_response()),
        Err(AppError::Validation(msg)) => {
            let campaigns = db::campaigns::list_campaigns_with_stats(&state.pool).await?;
            let global_retention_days = services::retention::get_default_retention_days(
                &state.pool,
                state.config.default_retention_days,
            )
            .await;
            Ok(HtmlTemplate(CampaignsListTemplate {
                user,
                active_nav: "campaigns",
                campaigns,
                search_query: String::new(),
                status_filter: "all".to_string(),
                global_retention_days,
                flash_error: Some(msg),
            })
            .into_response())
        }
        Err(err) => Err(err),
    }
}

pub async fn campaign_detail(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<String>,
) -> AppResult<impl IntoResponse> {
    let campaign = db::campaigns::find_campaign_by_id(&state.pool, &id)
        .await?
        .ok_or_else(|| AppError::NotFound("Campaign not found.".into()))?;

    let overview = db::analytics::dashboard_overview(&state.pool, Some(&id)).await?;
    let sessions = db::sessions::list_with_results_for_campaign(&state.pool, &id).await?;
    let participants = db::campaigns::list_participants(&state.pool).await?;
    let recent_activity = db::assessments::list_recent_activity(&state.pool, Some(&id), 20).await?;
    let global_retention_days = services::retention::get_default_retention_days(
        &state.pool,
        state.config.default_retention_days,
    )
    .await;

    Ok(HtmlTemplate(CampaignDetailTemplate {
        user,
        active_nav: "campaigns",
        campaign,
        overview,
        sessions,
        participants,
        recent_activity,
        global_retention_days,
        public_base_url: state.config.public_base_url.clone(),
        map_tile_url: state.config.map_tile_url.clone(),
        flash_error: None,
    }))
}

pub async fn campaign_edit_page(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<String>,
) -> AppResult<impl IntoResponse> {
    if !user.role.can_manage_campaigns() {
        return Err(AppError::Forbidden);
    }
    let campaign = db::campaigns::find_campaign_by_id(&state.pool, &id)
        .await?
        .ok_or_else(|| AppError::NotFound("Campaign not found.".into()))?;
    let global_retention_days = services::retention::get_default_retention_days(
        &state.pool,
        state.config.default_retention_days,
    )
    .await;

    Ok(HtmlTemplate(CampaignEditTemplate {
        user,
        active_nav: "campaigns",
        campaign,
        global_retention_days,
        flash_error: None,
    }))
}

pub async fn campaign_edit_submit(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(form): Form<EditCampaignForm>,
) -> AppResult<Response> {
    verify_csrf(&user.csrf_token, &headers, form._csrf.as_deref())?;
    let ua = extract_user_agent(&headers);

    let status = CampaignStatus::parse(&form.status)
        .ok_or_else(|| AppError::Validation("Invalid campaign status.".into()))?;

    let retention_days = form
        .retention_days
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|s| s.parse::<i64>().ok());

    let input = UpdateCampaignInput {
        name: form.name,
        description: form.description,
        status,
        authorization_notice: form.authorization_notice,
        collect_geolocation: form.collect_geolocation.is_some(),
        collect_camera_permission: form.collect_camera_permission.is_some(),
        default_session_ttl_hours: form.default_session_ttl_hours.unwrap_or(72),
        default_max_visits: form.default_max_visits.unwrap_or(3),
        retention_days,
        whatsapp_number: form.whatsapp_number,
        whatsapp_message: form.whatsapp_message,
    };

    match services::campaign::update_campaign(&state.pool, &user, &id, input, Some(&ip), Some(&ua))
        .await
    {
        Ok(_) => Ok(Redirect::to(&format!("/campaigns/{id}")).into_response()),
        Err(AppError::Validation(msg)) => {
            let campaign = db::campaigns::find_campaign_by_id(&state.pool, &id)
                .await?
                .ok_or_else(|| AppError::NotFound("Campaign not found.".into()))?;
            let global_retention_days = services::retention::get_default_retention_days(
                &state.pool,
                state.config.default_retention_days,
            )
            .await;
            Ok(HtmlTemplate(CampaignEditTemplate {
                user,
                active_nav: "campaigns",
                campaign,
                global_retention_days,
                flash_error: Some(msg),
            })
            .into_response())
        }
        Err(err) => Err(err),
    }
}

pub async fn delete_campaign(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(form): Form<DeleteCampaignForm>,
) -> AppResult<Response> {
    verify_csrf(&user.csrf_token, &headers, form._csrf.as_deref())?;
    let ua = extract_user_agent(&headers);
    let permanent = form.mode.as_deref().unwrap_or("permanent") != "archive";

    match services::campaign::delete_or_archive_campaign(
        &state.pool,
        &state.event_bus,
        &state.media_hub,
        &user,
        &id,
        permanent,
        Some(&ip),
        Some(&ua),
    )
    .await?
    {
        CampaignDeleteOutcome::Archived => {
            Ok(Redirect::to(&format!("/campaigns/{id}")).into_response())
        }
        CampaignDeleteOutcome::Deleted(_) => Ok(Redirect::to("/campaigns").into_response()),
    }
}

pub async fn campaign_live_partial(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<String>,
) -> AppResult<impl IntoResponse> {
    let campaign = db::campaigns::find_campaign_by_id(&state.pool, &id)
        .await?
        .ok_or_else(|| AppError::NotFound("Campaign not found.".into()))?;

    let overview = db::analytics::dashboard_overview(&state.pool, Some(&id)).await?;
    let sessions = db::sessions::list_with_results_for_campaign(&state.pool, &id).await?;

    Ok(HtmlTemplate(CampaignLivePartial {
        user,
        campaign,
        overview,
        sessions,
    }))
}

pub async fn update_campaign_status(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(form): Form<UpdateStatusForm>,
) -> AppResult<Response> {
    verify_csrf(&user.csrf_token, &headers, form._csrf.as_deref())?;
    let ua = extract_user_agent(&headers);

    let new_status = CampaignStatus::parse(&form.status)
        .ok_or_else(|| AppError::Validation("Invalid campaign status.".into()))?;

    services::campaign::change_campaign_status(
        &state.pool,
        &user,
        &id,
        new_status,
        Some(&ip),
        Some(&ua),
    )
    .await?;

    Ok(Redirect::to(&format!("/campaigns/{id}")).into_response())
}
