use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use axum::Form;
use serde::Deserialize;

use crate::error::{AppError, AppResult};
use crate::security::csrf::verify_csrf;
use crate::services;
use crate::state::AppState;
use crate::web::extractors::{extract_user_agent, AuthUser, ClientIp};
use crate::web::templates::{HtmlTemplate, ProfileTemplate};

#[derive(Debug, Deserialize)]
pub struct UpdateProfileForm {
    pub _csrf: Option<String>,
    pub email: String,
    pub display_name: String,
}

#[derive(Debug, Deserialize)]
pub struct ChangePasswordForm {
    pub _csrf: Option<String>,
    pub current_password: String,
    pub new_password: String,
    pub confirm_password: String,
}

pub async fn profile_page(AuthUser(user): AuthUser) -> AppResult<impl IntoResponse> {
    Ok(HtmlTemplate(ProfileTemplate {
        user,
        active_nav: "profile",
        flash_error: None,
        flash_success: None,
    }))
}

pub async fn update_profile(
    State(state): State<AppState>,
    AuthUser(mut user): AuthUser,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Form(form): Form<UpdateProfileForm>,
) -> AppResult<impl IntoResponse> {
    verify_csrf(&user.csrf_token, &headers, form._csrf.as_deref())?;
    let ua = extract_user_agent(&headers);

    match services::auth::update_own_profile(
        &state.pool,
        &user,
        &form.email,
        &form.display_name,
        Some(&ip),
        Some(&ua),
    )
    .await
    {
        Ok(()) => {
            user.email = form.email.trim().to_ascii_lowercase();
            user.display_name = form.display_name.trim().to_string();
            Ok(HtmlTemplate(ProfileTemplate {
                user,
                active_nav: "profile",
                flash_error: None,
                flash_success: Some(
                    "Profile updated. Use your updated login email/username on your next sign-in."
                        .into(),
                ),
            }))
        }
        Err(AppError::Validation(msg) | AppError::Conflict(msg)) => {
            Ok(HtmlTemplate(ProfileTemplate {
                user,
                active_nav: "profile",
                flash_error: Some(msg),
                flash_success: None,
            }))
        }
        Err(err) => Err(err),
    }
}

pub async fn change_password(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Form(form): Form<ChangePasswordForm>,
) -> AppResult<impl IntoResponse> {
    verify_csrf(&user.csrf_token, &headers, form._csrf.as_deref())?;
    let ua = extract_user_agent(&headers);

    match services::auth::change_own_password(
        &state.pool,
        &user,
        &form.current_password,
        &form.new_password,
        &form.confirm_password,
        Some(&ip),
        Some(&ua),
    )
    .await
    {
        Ok(revoked) => {
            let msg = if revoked > 0 {
                format!(
                    "Password changed securely (Argon2id). {revoked} other active session(s) were signed out."
                )
            } else {
                "Password changed securely (Argon2id).".to_string()
            };
            Ok(HtmlTemplate(ProfileTemplate {
                user,
                active_nav: "profile",
                flash_error: None,
                flash_success: Some(msg),
            }))
        }
        Err(AppError::Validation(msg)) => Ok(HtmlTemplate(ProfileTemplate {
            user,
            active_nav: "profile",
            flash_error: Some(msg),
            flash_success: None,
        })),
        Err(err) => Err(err),
    }
}
