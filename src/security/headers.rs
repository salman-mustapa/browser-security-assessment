use axum::extract::{Request, State};
use axum::http::{header, HeaderValue};
use axum::middleware::Next;
use axum::response::Response;

use crate::state::AppState;

const CSP_POLICY: &str = "default-src 'self'; \
    script-src 'self'; \
    style-src 'self' 'unsafe-inline'; \
    img-src 'self' data: blob: https://server.arcgisonline.com https://tile.openstreetmap.org https://*.tile.openstreetmap.org https://*.basemaps.cartocdn.com; \
    media-src 'self' blob:; \
    connect-src 'self'; \
    font-src 'self'; \
    object-src 'none'; \
    frame-ancestors 'none'; \
    base-uri 'self'; \
    form-action 'self'";

const STRICT_PERMISSIONS_POLICY: &str =
    "camera=(), geolocation=(), microphone=(), payment=(), usb=()";

const ASSESSMENT_PERMISSIONS_POLICY: &str =
    "camera=(self), geolocation=(self), microphone=(), payment=(), usb=()";

pub async fn security_headers_middleware(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    let path = req.uri().path().to_string();
    let is_assessment_route = path.starts_with("/a/") || path.starts_with("/api/assess/");
    let is_app_asset = path.starts_with("/static/js/") || path.starts_with("/static/css/");
    let forwarded_https = state.config.trust_proxy_headers
        && req
            .headers()
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
            .map(|v| v.eq_ignore_ascii_case("https"))
            .unwrap_or(false);

    let mut response = next.run(req).await;
    let headers = response.headers_mut();

    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    // Strictly hide Referer on public assessment token routes; send origin only on admin pages
    // so external map tile providers work cleanly without leaking paths or query params.
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static(if is_assessment_route {
            "no-referrer"
        } else {
            "strict-origin-when-cross-origin"
        }),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CSP_POLICY),
    );
    headers.insert(
        header::HeaderName::from_static("x-robots-tag"),
        HeaderValue::from_static("noindex, nofollow, noarchive"),
    );
    if !headers.contains_key("permissions-policy") {
        headers.insert(
            header::HeaderName::from_static("permissions-policy"),
            HeaderValue::from_static(if is_assessment_route {
                ASSESSMENT_PERMISSIONS_POLICY
            } else {
                STRICT_PERMISSIONS_POLICY
            }),
        );
    }

    let is_static_route = path.starts_with("/static/");
    if is_app_asset {
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-cache, must-revalidate"),
        );
    } else if !is_static_route && !headers.contains_key(header::CACHE_CONTROL) {
        // Prevent browsers and proxies from caching authenticated pages, PII, CSRF tokens, or exports.
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, no-store"),
        );
    }

    if state.config.cookie_secure || forwarded_https {
        headers.insert(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static("max-age=31536000; includeSubDomains"),
        );
    }

    response
}
