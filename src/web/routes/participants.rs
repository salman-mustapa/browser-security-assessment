use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use serde::Deserialize;

use crate::db;
use crate::error::{AppError, AppResult};
use crate::security::csrf::verify_csrf;
use crate::services;
use crate::state::AppState;
use crate::web::extractors::{extract_user_agent, AuthUser, ClientIp};
use crate::web::templates::{HtmlTemplate, ParticipantsListTemplate};

#[derive(Debug, Deserialize)]
pub struct CreateParticipantForm {
    pub _csrf: Option<String>,
    pub identifier: String,
    pub display_name: String,
    pub department: Option<String>,
    pub notes: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CsrfOnlyForm {
    pub _csrf: Option<String>,
}

pub async fn list_participants(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
) -> AppResult<impl IntoResponse> {
    let participants = db::campaigns::list_participants_with_stats(&state.pool).await?;
    Ok(HtmlTemplate(ParticipantsListTemplate {
        user,
        active_nav: "participants",
        participants,
        flash_error: None,
    }))
}

pub async fn create_participant(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Form(form): Form<CreateParticipantForm>,
) -> AppResult<Response> {
    verify_csrf(&user.csrf_token, &headers, form._csrf.as_deref())?;
    let ua = extract_user_agent(&headers);

    match services::campaign::register_participant(
        &state.pool,
        &user,
        &form.identifier,
        &form.display_name,
        form.department.as_deref(),
        form.notes.as_deref(),
        Some(&ip),
        Some(&ua),
    )
    .await
    {
        Ok(_) => Ok(Redirect::to("/participants").into_response()),
        Err(AppError::Validation(msg) | AppError::Conflict(msg)) => {
            let participants = db::campaigns::list_participants_with_stats(&state.pool).await?;
            Ok(HtmlTemplate(ParticipantsListTemplate {
                user,
                active_nav: "participants",
                participants,
                flash_error: Some(msg),
            })
            .into_response())
        }
        Err(err) => Err(err),
    }
}

pub async fn delete_participant(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(form): Form<CsrfOnlyForm>,
) -> AppResult<Response> {
    verify_csrf(&user.csrf_token, &headers, form._csrf.as_deref())?;
    let ua = extract_user_agent(&headers);
    services::campaign::delete_participant(&state.pool, &user, &id, Some(&ip), Some(&ua)).await?;
    Ok(Redirect::to("/participants").into_response())
}
