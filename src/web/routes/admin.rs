use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use chrono::Utc;
use serde::Deserialize;
use serde_json::json;

use crate::db;
use crate::domain::user::UserRole;
use crate::error::{AppError, AppResult};
use crate::security::csrf::verify_csrf;
use crate::services;
use crate::services::audit::{record_audit, AuditInput};
use crate::state::AppState;
use crate::web::extractors::{extract_user_agent, AuthUser, ClientIp};
use crate::web::templates::{
    AdminAuditLogsTemplate, AdminSettingsTemplate, AdminUsersTemplate, HtmlTemplate,
};

#[derive(Debug, Deserialize)]
pub struct CreateUserForm {
    pub _csrf: Option<String>,
    pub email: String,
    pub display_name: String,
    pub password: String,
    pub role: String,
}

#[derive(Debug, Deserialize)]
pub struct UpdateUserForm {
    pub _csrf: Option<String>,
    pub role: String,
    pub is_active: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateRetentionForm {
    pub _csrf: Option<String>,
    pub default_retention_days: i64,
}

#[derive(Debug, Deserialize)]
pub struct CsrfOnlyForm {
    pub _csrf: Option<String>,
}

pub async fn users_page(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
) -> AppResult<impl IntoResponse> {
    if !user.role.is_admin() {
        return Err(AppError::Forbidden);
    }
    let users = db::users::list_users(&state.pool).await?;
    Ok(HtmlTemplate(AdminUsersTemplate {
        user,
        active_nav: "admin_users",
        users,
        flash_error: None,
        flash_success: None,
    }))
}

pub async fn create_user(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Form(form): Form<CreateUserForm>,
) -> AppResult<Response> {
    if !user.role.is_admin() {
        return Err(AppError::Forbidden);
    }
    verify_csrf(&user.csrf_token, &headers, form._csrf.as_deref())?;
    let ua = extract_user_agent(&headers);

    let role = UserRole::parse(&form.role)
        .ok_or_else(|| AppError::Validation("Invalid role selected.".into()))?;

    match services::auth::create_staff_user(
        &state.pool,
        &user,
        &form.email,
        &form.display_name,
        &form.password,
        role,
        Some(&ip),
        Some(&ua),
    )
    .await
    {
        Ok(_) => {
            let users = db::users::list_users(&state.pool).await?;
            Ok(HtmlTemplate(AdminUsersTemplate {
                user,
                active_nav: "admin_users",
                users,
                flash_error: None,
                flash_success: Some("User account created.".into()),
            })
            .into_response())
        }
        Err(AppError::Validation(msg) | AppError::Conflict(msg)) => {
            let users = db::users::list_users(&state.pool).await?;
            Ok(HtmlTemplate(AdminUsersTemplate {
                user,
                active_nav: "admin_users",
                users,
                flash_error: Some(msg),
                flash_success: None,
            })
            .into_response())
        }
        Err(err) => Err(err),
    }
}

pub async fn update_user(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Path(target_id): Path<String>,
    Form(form): Form<UpdateUserForm>,
) -> AppResult<Response> {
    if !user.role.is_admin() {
        return Err(AppError::Forbidden);
    }
    verify_csrf(&user.csrf_token, &headers, form._csrf.as_deref())?;
    let ua = extract_user_agent(&headers);

    let role =
        UserRole::parse(&form.role).ok_or_else(|| AppError::Validation("Invalid role.".into()))?;
    let is_active =
        form.is_active.as_deref() == Some("1") || form.is_active.as_deref() == Some("on");

    services::auth::update_staff_user(
        &state.pool,
        &user,
        &target_id,
        is_active,
        role,
        Some(&ip),
        Some(&ua),
    )
    .await?;

    Ok(Redirect::to("/admin/users").into_response())
}

pub async fn settings_page(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
) -> AppResult<impl IntoResponse> {
    if !user.role.is_admin() {
        return Err(AppError::Forbidden);
    }
    let default_retention_days = services::retention::get_default_retention_days(
        &state.pool,
        state.config.default_retention_days,
    )
    .await;

    Ok(HtmlTemplate(AdminSettingsTemplate {
        user,
        active_nav: "admin_settings",
        default_retention_days,
        cookie_secure: state.config.cookie_secure,
        trust_proxy_headers: state.config.trust_proxy_headers,
        geoip_loaded: state.geoip.is_loaded(),
        flash_message: None,
    }))
}

pub async fn update_retention_settings(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Form(form): Form<UpdateRetentionForm>,
) -> AppResult<impl IntoResponse> {
    if !user.role.is_admin() {
        return Err(AppError::Forbidden);
    }
    verify_csrf(&user.csrf_token, &headers, form._csrf.as_deref())?;
    let ua = extract_user_agent(&headers);

    let days = form.default_retention_days.clamp(1, 3650);
    let now = Utc::now().to_rfc3339();
    db::audit::upsert_setting(
        &state.pool,
        "default_retention_days",
        &days.to_string(),
        Some(&user.user_id),
        &now,
    )
    .await?;

    record_audit(
        &state.pool,
        AuditInput {
            actor: Some(&user),
            actor_email_override: None,
            action: "admin.settings.retention_updated",
            target_type: Some("app_settings"),
            target_id: Some("default_retention_days"),
            outcome: "success",
            ip_address: Some(&ip),
            user_agent: Some(&ua),
            details: Some(json!({ "default_retention_days": days })),
        },
    )
    .await;

    Ok(HtmlTemplate(AdminSettingsTemplate {
        user,
        active_nav: "admin_settings",
        default_retention_days: days,
        cookie_secure: state.config.cookie_secure,
        trust_proxy_headers: state.config.trust_proxy_headers,
        geoip_loaded: state.geoip.is_loaded(),
        flash_message: Some(format!(
            "Default data retention policy updated to {days} days."
        )),
    }))
}

pub async fn run_retention_now(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Form(form): Form<CsrfOnlyForm>,
) -> AppResult<impl IntoResponse> {
    if !user.role.is_admin() {
        return Err(AppError::Forbidden);
    }
    verify_csrf(&user.csrf_token, &headers, form._csrf.as_deref())?;
    let ua = extract_user_agent(&headers);

    let summary =
        services::retention::run_retention_cycle(&state.pool, state.config.default_retention_days)
            .await?;

    record_audit(
        &state.pool,
        AuditInput {
            actor: Some(&user),
            actor_email_override: None,
            action: "admin.retention.manual_run",
            target_type: Some("system"),
            target_id: None,
            outcome: "success",
            ip_address: Some(&ip),
            user_agent: Some(&ua),
            details: Some(json!({
                "expired_sessions": summary.expired_sessions,
                "purged_auth_sessions": summary.purged_auth_sessions,
                "purged_assessment_rows": summary.purged_assessment_rows
            })),
        },
    )
    .await;

    Ok(HtmlTemplate(AdminSettingsTemplate {
        user,
        active_nav: "admin_settings",
        default_retention_days: summary.effective_default_days,
        cookie_secure: state.config.cookie_secure,
        trust_proxy_headers: state.config.trust_proxy_headers,
        geoip_loaded: state.geoip.is_loaded(),
        flash_message: Some(format!(
            "Retention run completed: {} sessions expired, {} auth sessions purged, {} old records removed.",
            summary.expired_sessions, summary.purged_auth_sessions, summary.purged_assessment_rows
        )),
    }))
}

pub async fn audit_logs_page(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
) -> AppResult<impl IntoResponse> {
    if !user.role.is_admin() {
        return Err(AppError::Forbidden);
    }
    let logs = db::audit::list_audit_logs(&state.pool, 200).await?;
    Ok(HtmlTemplate(AdminAuditLogsTemplate {
        user,
        active_nav: "admin_audit",
        logs,
    }))
}
