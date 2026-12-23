use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use cookie::{Cookie, SameSite};
use serde::Deserialize;

use crate::error::{AppError, AppResult};
use crate::security::csrf::verify_csrf;
use crate::security::rate_limit::RateLimitScope;
use crate::services;
use crate::state::AppState;
use crate::web::extractors::{extract_user_agent, is_https_request, AuthUser, ClientIp};
use crate::web::templates::{HtmlTemplate, LoginTemplate};

#[derive(Debug, Deserialize)]
pub struct LoginForm {
    pub email: String,
    pub password: String,
}

#[derive(Debug, Deserialize)]
pub struct LogoutForm {
    pub _csrf: Option<String>,
}

pub async fn login_page() -> impl IntoResponse {
    HtmlTemplate(LoginTemplate {
        error: None,
        email: String::new(),
    })
}

pub async fn login_submit(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Form(form): Form<LoginForm>,
) -> Response {
    if !state.rate_limiter.check(RateLimitScope::Auth, &ip) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            HtmlTemplate(LoginTemplate {
                error: Some(
                    "Too many sign-in attempts. Please wait a minute and try again.".into(),
                ),
                email: form.email,
            }),
        )
            .into_response();
    }

    let ua = extract_user_agent(&headers);

    match services::auth::login(
        &state.pool,
        &state.config,
        &form.email,
        &form.password,
        Some(&ip),
        Some(&ua),
    )
    .await
    {
        Ok(login_ok) => {
            let use_secure = state.config.cookie_secure
                || is_https_request(&headers, state.config.trust_proxy_headers);
            let mut cookie =
                Cookie::build((state.config.cookie_name(), login_ok.raw_session_token))
                    .path("/")
                    .http_only(true)
                    .same_site(SameSite::Lax)
                    .max_age(cookie::time::Duration::hours(
                        state.config.session_ttl_hours,
                    ));

            if use_secure {
                cookie = cookie.secure(true);
            }

            let mut response = Redirect::to("/dashboard").into_response();
            if let Ok(val) = HeaderValue::from_str(&cookie.build().to_string()) {
                response.headers_mut().append(header::SET_COOKIE, val);
            }
            response
        }
        Err(AppError::TooManyRequests) => (
            StatusCode::TOO_MANY_REQUESTS,
            HtmlTemplate(LoginTemplate {
                error: Some(
                    "Account temporarily locked after repeated failed attempts. Try again later."
                        .into(),
                ),
                email: form.email,
            }),
        )
            .into_response(),
        Err(_) => (
            StatusCode::UNAUTHORIZED,
            HtmlTemplate(LoginTemplate {
                error: Some("Invalid username/email or password.".into()),
                email: form.email,
            }),
        )
            .into_response(),
    }
}

pub async fn logout(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Form(form): Form<LogoutForm>,
) -> AppResult<Response> {
    verify_csrf(&user.csrf_token, &headers, form._csrf.as_deref())?;
    let ua = extract_user_agent(&headers);
    services::auth::logout(&state.pool, &user, Some(&ip), Some(&ua)).await?;

    let use_secure =
        state.config.cookie_secure || is_https_request(&headers, state.config.trust_proxy_headers);
    let mut cookie = Cookie::build((state.config.cookie_name(), ""))
        .path("/")
        .http_only(true)
        .same_site(SameSite::Lax)
        .max_age(cookie::time::Duration::ZERO);
    if use_secure {
        cookie = cookie.secure(true);
    }

    let mut response = Redirect::to("/login").into_response();
    if let Ok(val) = HeaderValue::from_str(&cookie.build().to_string()) {
        response.headers_mut().append(header::SET_COOKIE, val);
    }
    Ok(response)
}
