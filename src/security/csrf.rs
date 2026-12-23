use axum::http::HeaderMap;

use crate::error::{AppError, AppResult};
use crate::security::tokens::constant_time_eq;

/// Verifies synchronizer CSRF token from either `X-CSRF-Token` header or form field,
/// and validates `Sec-Fetch-Site` when sent by modern browsers.
pub fn verify_csrf(
    expected_token: &str,
    headers: &HeaderMap,
    form_token: Option<&str>,
) -> AppResult<()> {
    if let Some(sec_fetch_site) = headers
        .get("sec-fetch-site")
        .and_then(|v| v.to_str().ok())
    {
        if !matches!(sec_fetch_site, "same-origin" | "same-site" | "none") {
            return Err(AppError::CsrfInvalid);
        }
    }

    let provided = headers
        .get("x-csrf-token")
        .and_then(|v| v.to_str().ok())
        .or(form_token)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    match provided {
        Some(token) if constant_time_eq(expected_token, token) => Ok(()),
        _ => Err(AppError::CsrfInvalid),
    }
}
