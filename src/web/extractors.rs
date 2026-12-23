use std::net::{IpAddr, SocketAddr};

use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::request::Parts;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::Json;
use cookie::Cookie;
use serde_json::json;

use crate::domain::user::AuthenticatedUser;
use crate::services::auth::authenticate_cookie;
use crate::state::AppState;

pub struct AuthUser(pub AuthenticatedUser);

pub enum AuthRejection {
    RedirectLogin,
    HtmxRedirectLogin,
    UnauthorizedJson,
}

impl IntoResponse for AuthRejection {
    fn into_response(self) -> Response {
        match self {
            Self::RedirectLogin => Redirect::to("/login").into_response(),
            Self::HtmxRedirectLogin => {
                let mut res = StatusCode::UNAUTHORIZED.into_response();
                res.headers_mut()
                    .insert("HX-Redirect", HeaderValue::from_static("/login"));
                res
            }
            Self::UnauthorizedJson => (
                StatusCode::UNAUTHORIZED,
                Json(json!({ "error": "Authentication required", "status": 401 })),
            )
                .into_response(),
        }
    }
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = AuthRejection;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let path = parts.uri.path();
        let is_api_or_stream = path.starts_with("/api/")
            || path.starts_with("/events/")
            || path.starts_with("/reports/");
        let is_htmx = parts.headers.contains_key("hx-request");

        let reject = || {
            if is_api_or_stream {
                AuthRejection::UnauthorizedJson
            } else if is_htmx {
                AuthRejection::HtmxRedirectLogin
            } else {
                AuthRejection::RedirectLogin
            }
        };

        let cookie_name = state.config.cookie_name();
        let raw_token = extract_cookie(&parts.headers, cookie_name).ok_or_else(reject)?;

        match authenticate_cookie(&state.pool, &raw_token).await {
            Ok(Some(user)) => Ok(AuthUser(user)),
            _ => Err(reject()),
        }
    }
}

pub struct ClientIp(pub String);

impl FromRequestParts<AppState> for ClientIp {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        if state.config.trust_proxy_headers {
            // Prefer Cloudflare's authoritative client IP header when behind Cloudflare Tunnel;
            // strictly validate IPv4/IPv6 syntax to prevent header injection into logs/rate-limiter.
            if let Some(cf_ip) = parts
                .headers
                .get("cf-connecting-ip")
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .and_then(|s| s.parse::<IpAddr>().ok())
            {
                return Ok(ClientIp(cf_ip.to_string()));
            }
            if let Some(xff) = parts
                .headers
                .get("x-forwarded-for")
                .and_then(|v| v.to_str().ok())
            {
                if let Some(first) = xff
                    .split(',')
                    .next()
                    .map(str::trim)
                    .and_then(|s| s.parse::<IpAddr>().ok())
                {
                    return Ok(ClientIp(first.to_string()));
                }
            }
            if let Some(xri) = parts
                .headers
                .get("x-real-ip")
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .and_then(|s| s.parse::<IpAddr>().ok())
            {
                return Ok(ClientIp(xri.to_string()));
            }
        }

        let ip = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ci| ci.0.ip().to_string())
            .unwrap_or_else(|| "127.0.0.1".to_string());

        Ok(ClientIp(ip))
    }
}

pub fn extract_cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    for val in headers.get_all(header::COOKIE) {
        let Ok(raw) = val.to_str() else { continue };
        for part in raw.split(';') {
            if let Ok(c) = Cookie::parse(part.trim()) {
                if c.name() == name {
                    return Some(c.value().to_string());
                }
            }
        }
    }
    None
}

pub fn extract_user_agent(headers: &HeaderMap) -> String {
    headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("Unknown")
        .chars()
        .take(512)
        .collect()
}

pub fn is_https_request(headers: &HeaderMap, trust_proxy: bool) -> bool {
    if !trust_proxy {
        return false;
    }
    headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.eq_ignore_ascii_case("https"))
        .unwrap_or(false)
}

#[derive(Debug, Default, Clone)]
pub struct ProxyGeoHints {
    pub country_code: Option<String>,
    pub region: Option<String>,
    pub city: Option<String>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
}

pub fn extract_proxy_geo_hints(headers: &HeaderMap, trust_proxy: bool) -> ProxyGeoHints {
    if !trust_proxy {
        return ProxyGeoHints::default();
    }
    let header_str = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "XX" && *s != "T1")
            .map(ToString::to_string)
    };
    ProxyGeoHints {
        country_code: header_str("cf-ipcountry"),
        region: header_str("cf-region"),
        city: header_str("cf-ipcity"),
        latitude: header_str("cf-iplatitude").and_then(|s| s.parse::<f64>().ok()),
        longitude: header_str("cf-iplongitude").and_then(|s| s.parse::<f64>().ok()),
    }
}
