mod common;

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use serde_json::{json, Value};

use common::{body_to_string, url_encode, TestApp};

#[tokio::test]
async fn healthz_and_security_headers_work() {
    let app = TestApp::spawn().await;

    let res = app
        .send(
            Request::builder()
                .uri("/healthz")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers().get(header::X_CONTENT_TYPE_OPTIONS).unwrap(),
        "nosniff"
    );
    assert_eq!(res.headers().get(header::X_FRAME_OPTIONS).unwrap(), "DENY");
    assert_eq!(
        res.headers().get(header::REFERRER_POLICY).unwrap(),
        "strict-origin-when-cross-origin"
    );
    let perm = res
        .headers()
        .get("permissions-policy")
        .unwrap()
        .to_str()
        .unwrap();
    assert!(perm.contains("camera=()"));
    assert!(perm.contains("geolocation=()"));

    let body: Value = serde_json::from_str(&body_to_string(res).await).unwrap();
    assert_eq!(body["status"], "ok");
}

#[tokio::test]
async fn auth_csrf_and_rbac_are_enforced() {
    let app = TestApp::spawn().await;

    // Unauthenticated API request returns 401
    let unauth_api = app
        .send(
            Request::builder()
                .uri("/api/analytics/overview")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(unauth_api.status(), StatusCode::UNAUTHORIZED);

    // Unauthenticated HTML route redirects to /login
    let unauth_dash = app
        .send(
            Request::builder()
                .uri("/dashboard")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(unauth_dash.status(), StatusCode::SEE_OTHER);

    // Login as bootstrapped admin
    let (admin_cookie, admin_csrf) = app.login("admin@bsap.local", "AdminPassword123!").await;

    // Verify raw cookie token is NOT stored in plaintext in auth_sessions
    let raw_token = admin_cookie.split('=').nth(1).unwrap();
    let (plaintext_count,): (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM auth_sessions WHERE token_hash = ?")
            .bind(raw_token)
            .fetch_one(&app.state.pool)
            .await
            .unwrap();
    assert_eq!(plaintext_count, 0, "Session token must be stored hashed");

    // Missing CSRF token on state-changing endpoint returns 403
    let missing_csrf = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri("/campaigns")
                .header(header::COOKIE, &admin_cookie)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(
                    "name=NoCsrf&authorization_notice=Authorized+security+assessment+notice",
                ))
                .unwrap(),
        )
        .await;
    assert_eq!(missing_csrf.status(), StatusCode::FORBIDDEN);

    // Admin creates a Viewer user
    let create_viewer = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri("/admin/users")
                .header(header::COOKIE, &admin_cookie)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(format!(
                    "_csrf={}&email={}&display_name=ReadOnly+Viewer&password={}&role=viewer",
                    url_encode(&admin_csrf),
                    url_encode("viewer@bsap.local"),
                    url_encode("ViewerPass123!")
                )))
                .unwrap(),
        )
        .await;
    assert_eq!(create_viewer.status(), StatusCode::OK);

    // Login as Viewer and verify RBAC restrictions
    let (viewer_cookie, viewer_csrf) = app.login("viewer@bsap.local", "ViewerPass123!").await;

    // Viewer cannot access /admin/users
    let viewer_admin = app
        .send(
            Request::builder()
                .uri("/admin/users")
                .header(header::COOKIE, &viewer_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(viewer_admin.status(), StatusCode::FORBIDDEN);

    // Viewer cannot create campaigns
    let viewer_create = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri("/campaigns")
                .header(header::COOKIE, &viewer_cookie)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(format!(
                    "_csrf={}&name=ForbiddenCamp&authorization_notice=Authorized+notice+text+here",
                    url_encode(&viewer_csrf)
                )))
                .unwrap(),
        )
        .await;
    assert_eq!(viewer_create.status(), StatusCode::FORBIDDEN);

    // Viewer CAN read overview API
    let viewer_ok = app
        .send(
            Request::builder()
                .uri("/api/analytics/overview")
                .header(header::COOKIE, &viewer_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(viewer_ok.status(), StatusCode::OK);
}

#[tokio::test]
async fn end_to_end_campaign_assessment_analytics_export_and_revocation() {
    let app = TestApp::spawn().await;
    let (cookie, csrf) = app.login("admin@bsap.local", "AdminPassword123!").await;

    // 1. Register participant (with formula-like notes/name check for CSV safety)
    let p_res = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri("/participants")
                .header(header::COOKIE, &cookie)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(format!(
                    "_csrf={}&identifier=emp-1001&display_name=Alice+Security&department=SecOps",
                    url_encode(&csrf)
                )))
                .unwrap(),
        )
        .await;
    assert_eq!(p_res.status(), StatusCode::SEE_OTHER);

    let (participant_id,): (String,) =
        sqlx::query_as("SELECT id FROM participants WHERE identifier = 'emp-1001'")
            .fetch_one(&app.state.pool)
            .await
            .unwrap();

    // 2. Create active campaign with WhatsApp contact action
    let c_res = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri("/campaigns")
                .header(header::COOKIE, &cookie)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(format!(
                    "_csrf={}&name=Q4+Browser+Audit&authorization_notice=Authorized+internal+browser+assessment&collect_geolocation=1&collect_camera_permission=1&default_session_ttl_hours=24&default_max_visits=2&whatsapp_number=6281234567890&whatsapp_message=Completed+security+check&activate_immediately=1",
                    url_encode(&csrf)
                )))
                .unwrap(),
        )
        .await;
    assert_eq!(c_res.status(), StatusCode::SEE_OTHER);
    let location = c_res
        .headers()
        .get(header::LOCATION)
        .unwrap()
        .to_str()
        .unwrap();
    let campaign_id = location.trim_start_matches("/campaigns/").to_string();

    // 3. Issue unique session URL assigned to participant
    let s_res = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/campaigns/{campaign_id}/sessions"))
                .header(header::COOKIE, &cookie)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(format!(
                    "_csrf={}&participant_id={}&ttl_hours=24&max_visits=1",
                    url_encode(&csrf),
                    url_encode(&participant_id)
                )))
                .unwrap(),
        )
        .await;
    assert_eq!(s_res.status(), StatusCode::SEE_OTHER);

    let (session_id, access_token): (String, String) = sqlx::query_as(
        "SELECT id, access_token FROM assessment_sessions WHERE campaign_id = ? LIMIT 1",
    )
    .bind(&campaign_id)
    .fetch_one(&app.state.pool)
    .await
    .unwrap();
    assert!(access_token.len() >= 40, "Token must have high entropy");

    // 4. Open public assessment page & verify scoped Permissions-Policy
    let page_res = app
        .send(
            Request::builder()
                .uri(format!("/a/{access_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(page_res.status(), StatusCode::OK);
    let perm_header = page_res
        .headers()
        .get("permissions-policy")
        .unwrap()
        .to_str()
        .unwrap();
    assert!(perm_header.contains("camera=(self)"));
    assert!(perm_header.contains("geolocation=(self)"));
    assert_eq!(
        page_res.headers().get(header::REFERRER_POLICY).unwrap(),
        "no-referrer"
    );
    let page_html = body_to_string(page_res).await;
    assert!(page_html.contains("https://wa.me/6281234567890?text=Completed%20security%20check"));

    // Unauthorized WebRTC signal before explicit live video consent must return 403 Forbidden
    let unauth_sig = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/assess/{access_token}/webrtc/signal"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "kind": "offer", "payload": {} }).to_string(),
                ))
                .unwrap(),
        )
        .await;
    assert_eq!(unauth_sig.status(), StatusCode::FORBIDDEN);

    // Second page open exceeds max_visits=1 -> 410 Gone
    let over_limit = app
        .send(
            Request::builder()
                .uri(format!("/a/{access_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(over_limit.status(), StatusCode::GONE);

    // 5. Submit explicit consent (authorizing live video), browser, geolocation, camera, ephemeral frame, admin stop, complete
    let consent_res = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/assess/{access_token}/consent"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "live_video_authorized": true }).to_string(),
                ))
                .unwrap(),
        )
        .await;
    assert_eq!(consent_res.status(), StatusCode::OK);

    let browser_res = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/assess/{access_token}/browser"))
                .header(header::CONTENT_TYPE, "application/json")
                .header(
                    header::USER_AGENT,
                    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36",
                )
                .body(Body::from(
                    json!({
                        "screen_width": 1920,
                        "screen_height": 1080,
                        "viewport_width": 1440,
                        "viewport_height": 900,
                        "pixel_ratio": 2.0,
                        "language": "en-US",
                        "languages": ["en-US", "en"],
                        "timezone": "Asia/Makassar",
                        "platform": "MacIntel",
                        "cookies_enabled": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await;
    assert_eq!(browser_res.status(), StatusCode::OK);
    let browser_json: Value = serde_json::from_str(&body_to_string(browser_res).await).unwrap();
    assert_eq!(browser_json["browser"], "Chrome");
    assert_eq!(browser_json["os"], "macOS");
    assert_eq!(browser_json["device_category"], "desktop");

    // Denied geolocation must never persist coordinates even if sent
    let geo_denied = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/assess/{access_token}/geolocation"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "api_supported": true,
                        "initial_permission_state": "prompt",
                        "outcome": "denied",
                        "gps_latitude": 1.23,
                        "gps_longitude": 4.56,
                        "response_ms": 1200,
                        "error_code": 1
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await;
    assert_eq!(geo_denied.status(), StatusCode::OK);

    // Granted geolocation persists GPS coordinates with browser_gps source
    let geo_granted = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/assess/{access_token}/geolocation"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "api_supported": true,
                        "initial_permission_state": "prompt",
                        "outcome": "granted",
                        "is_update": false,
                        "gps_latitude": -6.2088,
                        "gps_longitude": 106.8456,
                        "gps_accuracy_m": 25.0,
                        "response_ms": 850
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await;
    assert_eq!(geo_granted.status(), StatusCode::OK);

    // Live geolocation update via watchPosition()
    let geo_live = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/assess/{access_token}/geolocation"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "api_supported": true,
                        "initial_permission_state": "granted",
                        "outcome": "granted",
                        "is_update": true,
                        "gps_latitude": -6.2091,
                        "gps_longitude": 106.8460,
                        "gps_accuracy_m": 12.0
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await;
    assert_eq!(geo_live.status(), StatusCode::OK);

    // Camera permission check + live local preview stream start/stop (metadata only)
    let cam_res = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/assess/{access_token}/camera"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "api_supported": true,
                        "is_secure_context": true,
                        "device_available": true,
                        "camera_device_count": 1,
                        "initial_permission_state": "prompt",
                        "outcome": "granted",
                        "stream_status": "active",
                        "stream_width": 1280,
                        "stream_height": 720,
                        "response_ms": 620
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await;
    assert_eq!(cam_res.status(), StatusCode::OK);

    let cam_start = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/assess/{access_token}/camera/stream"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "status": "active", "stream_width": 1280, "stream_height": 720 })
                        .to_string(),
                ))
                .unwrap(),
        )
        .await;
    assert_eq!(cam_start.status(), StatusCode::OK);

    // Authorized WebRTC signal & ephemeral preview frame work when explicitly consented
    let auth_sig = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/assess/{access_token}/webrtc/signal"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "kind": "offer", "payload": { "type": "offer", "sdp": "v=0" } })
                        .to_string(),
                ))
                .unwrap(),
        )
        .await;
    assert_eq!(auth_sig.status(), StatusCode::OK);

    let frame_up = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/assess/{access_token}/camera/frame"))
                .header(header::CONTENT_TYPE, "image/jpeg")
                .body(Body::from(vec![0xFFu8, 0xD8, 0xFF, 0xD9]))
                .unwrap(),
        )
        .await;
    assert_eq!(frame_up.status(), StatusCode::OK);

    let frame_get = app
        .send(
            Request::builder()
                .uri(format!("/sessions/{session_id}/camera/frame"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(frame_get.status(), StatusCode::OK);

    // Admin stopping stream immediately clears ephemeral frame buffer
    let admin_stop = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/sessions/{session_id}/webrtc/stop"))
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &csrf)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(admin_stop.status(), StatusCode::OK);

    let frame_after_stop = app
        .send(
            Request::builder()
                .uri(format!("/sessions/{session_id}/camera/frame"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(frame_after_stop.status(), StatusCode::NO_CONTENT);

    let hb_res = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/assess/{access_token}/heartbeat"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await;
    assert_eq!(hb_res.status(), StatusCode::OK);

    let cam_stop = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/assess/{access_token}/camera/stream"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "status": "stopped", "reason": "participant_stopped" }).to_string(),
                ))
                .unwrap(),
        )
        .await;
    assert_eq!(cam_stop.status(), StatusCode::OK);

    // Participant endpoint must reject completion (admin-exclusive control)
    let participant_complete = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/assess/{access_token}/complete"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await;
    assert_eq!(participant_complete.status(), StatusCode::FORBIDDEN);

    // Administrator completes the session via /sessions/{id}/complete
    let done_res = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/sessions/{session_id}/complete"))
                .header(header::COOKIE, &cookie)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(format!(
                    "_csrf={}&redirect_to=/sessions/{session_id}",
                    url_encode(&csrf)
                )))
                .unwrap(),
        )
        .await;
    assert_eq!(done_res.status(), StatusCode::SEE_OTHER);

    // 6. Verify Analytics Overview & Geo Map API (latest per session, no duplicate inflation)
    let overview_res = app
        .send(
            Request::builder()
                .uri(format!("/api/analytics/overview?campaign_id={campaign_id}"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(overview_res.status(), StatusCode::OK);
    let overview: Value = serde_json::from_str(&body_to_string(overview_res).await).unwrap();
    assert_eq!(overview["completed_sessions"], 1);
    assert_eq!(overview["geo_granted"], 1);
    assert_eq!(overview["camera_granted"], 1);

    // Verify all real-time HTMX partials render 200 OK
    for partial in [
        "/dashboard/partials/sessions".to_string(),
        format!("/campaigns/{campaign_id}/partials/live"),
        format!("/sessions/{session_id}/partials/live"),
    ] {
        let pres = app
            .send(
                Request::builder()
                    .uri(&partial)
                    .header(header::COOKIE, &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
        assert_eq!(pres.status(), StatusCode::OK, "Partial {partial} failed");
    }

    let geo_api_res = app
        .send(
            Request::builder()
                .uri(format!("/api/analytics/geo?campaign_id={campaign_id}"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(geo_api_res.status(), StatusCode::OK);
    let geo_pts: Vec<Value> = serde_json::from_str(&body_to_string(geo_api_res).await).unwrap();
    assert_eq!(geo_pts.len(), 1);
    assert_eq!(geo_pts[0]["source"], "browser_gps");

    // Verify per-session live map endpoint returns that exact session's GPS coordinates
    let session_geo_res = app
        .send(
            Request::builder()
                .uri(format!("/api/analytics/geo?session_id={session_id}"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(session_geo_res.status(), StatusCode::OK);
    let session_geo_pts: Vec<Value> =
        serde_json::from_str(&body_to_string(session_geo_res).await).unwrap();
    assert_eq!(session_geo_pts.len(), 1);
    assert_eq!(session_geo_pts[0]["session_id"], session_id);
    assert_eq!(session_geo_pts[0]["source"], "browser_gps");

    // 7. Verify CSV and JSON Exports
    let csv_res = app
        .send(
            Request::builder()
                .uri(format!("/reports/export.csv?campaign_id={campaign_id}"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(csv_res.status(), StatusCode::OK);
    let csv_text = body_to_string(csv_res).await;
    assert!(csv_text.contains("Alice Security"));
    assert!(csv_text.contains("browser_gps"));

    let json_res = app
        .send(
            Request::builder()
                .uri(format!("/reports/export.json?campaign_id={campaign_id}"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(json_res.status(), StatusCode::OK);
    let json_report: Value = serde_json::from_str(&body_to_string(json_res).await).unwrap();
    assert_eq!(json_report["record_count"], 1);

    // 8. Verify Session Detail page renders full lifecycle timeline
    let detail_res = app
        .send(
            Request::builder()
                .uri(format!("/sessions/{session_id}"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(detail_res.status(), StatusCode::OK);
    let detail_html = body_to_string(detail_res).await;
    assert!(detail_html.contains("geolocation_permission_result"));
    assert!(detail_html.contains("geolocation_updated"));
    assert!(detail_html.contains("camera_permission_result"));
    assert!(detail_html.contains("camera_stream_started"));
    assert!(detail_html.contains("camera_stream_stopped"));
    assert!(detail_html.contains("session_completed"));
    assert!(detail_html.contains("Alice Security"));

    // 9. Issue a second session and revoke it -> public access must be denied (410 Gone)
    let s2_res = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/campaigns/{campaign_id}/sessions"))
                .header(header::COOKIE, &cookie)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(format!("_csrf={}", url_encode(&csrf))))
                .unwrap(),
        )
        .await;
    assert_eq!(s2_res.status(), StatusCode::SEE_OTHER);

    let (s2_id, s2_token): (String, String) =
        sqlx::query_as("SELECT id, access_token FROM assessment_sessions WHERE id != ? LIMIT 1")
            .bind(&session_id)
            .fetch_one(&app.state.pool)
            .await
            .unwrap();

    let revoke_res = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/sessions/{s2_id}/revoke"))
                .header(header::COOKIE, &cookie)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(format!(
                    "_csrf={}&reason=No+longer+needed",
                    url_encode(&csrf)
                )))
                .unwrap(),
        )
        .await;
    assert_eq!(revoke_res.status(), StatusCode::SEE_OTHER);

    let revoked_access = app
        .send(
            Request::builder()
                .uri(format!("/a/{s2_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(revoked_access.status(), StatusCode::GONE);
    let revoked_html = body_to_string(revoked_access).await;
    assert!(revoked_html.contains("Revoked"));
}

#[tokio::test]
async fn heartbeat_timeout_marks_session_disconnected_and_stops_camera_state() {
    let app = TestApp::spawn().await;
    let (cookie, csrf) = app.login("admin@bsap.local", "AdminPassword123!").await;

    let c_res = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri("/campaigns")
                .header(header::COOKIE, &cookie)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(format!(
                    "_csrf={}&name=Heartbeat+Test&authorization_notice=Authorized+heartbeat+disconnect+test&collect_geolocation=1&collect_camera_permission=1&activate_immediately=1",
                    url_encode(&csrf)
                )))
                .unwrap(),
        )
        .await;
    let camp_id = c_res
        .headers()
        .get(header::LOCATION)
        .unwrap()
        .to_str()
        .unwrap()
        .trim_start_matches("/campaigns/")
        .to_string();

    app.send(
        Request::builder()
            .method(Method::POST)
            .uri(format!("/campaigns/{camp_id}/sessions"))
            .header(header::COOKIE, &cookie)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(Body::from(format!("_csrf={}", url_encode(&csrf))))
            .unwrap(),
    )
    .await;

    let (session_id, token): (String, String) = sqlx::query_as(
        "SELECT id, access_token FROM assessment_sessions WHERE campaign_id = ? LIMIT 1",
    )
    .bind(&camp_id)
    .fetch_one(&app.state.pool)
    .await
    .unwrap();

    // Open session & start camera stream
    app.send(
        Request::builder()
            .uri(format!("/a/{token}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    app.send(
        Request::builder()
            .method(Method::POST)
            .uri(format!("/api/assess/{token}/camera"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({
                    "api_supported": true,
                    "is_secure_context": true,
                    "device_available": true,
                    "camera_device_count": 1,
                    "initial_permission_state": "prompt",
                    "outcome": "granted",
                    "stream_status": "active",
                    "stream_width": 640,
                    "stream_height": 480
                })
                .to_string(),
            ))
            .unwrap(),
    )
    .await;

    // Simulate stale heartbeat (60s old) and run timeout detector
    let stale_ts = (chrono::Utc::now() - chrono::Duration::seconds(60)).to_rfc3339();
    sqlx::query("UPDATE assessment_sessions SET last_heartbeat_at = ? WHERE id = ?")
        .bind(&stale_ts)
        .bind(&session_id)
        .execute(&app.state.pool)
        .await
        .unwrap();

    let count = bsap::services::heartbeat::check_timed_out_sessions(
        &app.state.pool,
        &app.state.event_bus,
        &app.state.media_hub,
        30,
    )
    .await
    .unwrap();
    assert_eq!(count, 1);

    let (conn_status, cam_stream): (String, String) = sqlx::query_as(
        "SELECT connection_status, camera_stream_status FROM assessment_sessions WHERE id = ?",
    )
    .bind(&session_id)
    .fetch_one(&app.state.pool)
    .await
    .unwrap();
    assert_eq!(conn_status, "disconnected");
    assert_eq!(cam_stream, "stopped");

    let (disconnect_events,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM assessment_events WHERE session_id = ? AND event_type = 'session_disconnected'",
    )
    .bind(&session_id)
    .fetch_one(&app.state.pool)
    .await
    .unwrap();
    assert_eq!(disconnect_events, 1);

    // Admin can explicitly complete the session from the session detail page
    let admin_complete = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/sessions/{session_id}/complete"))
                .header(header::COOKIE, &cookie)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(format!(
                    "_csrf={}&redirect_to=/sessions/{session_id}",
                    url_encode(&csrf)
                )))
                .unwrap(),
        )
        .await;
    assert_eq!(admin_complete.status(), StatusCode::SEE_OTHER);

    let (final_status,): (String,) =
        sqlx::query_as("SELECT status FROM assessment_sessions WHERE id = ?")
            .bind(&session_id)
            .fetch_one(&app.state.pool)
            .await
            .unwrap();
    assert_eq!(final_status, "completed");

    let (admin_complete_audit,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM audit_logs WHERE action = 'session.completed_by_admin' AND target_id = ?",
    )
    .bind(&session_id)
    .fetch_one(&app.state.pool)
    .await
    .unwrap();
    assert_eq!(admin_complete_audit, 1);
}

#[tokio::test]
async fn campaign_crud_distinct_visits_expiration_and_transactional_deletion() {
    let app = TestApp::spawn().await;
    let (admin_cookie, admin_csrf) = app.login("admin@bsap.local", "AdminPassword123!").await;

    // 1. Create campaign with clean wa.me number (no prefilled message) & retention override
    let c_res = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri("/campaigns")
                .header(header::COOKIE, &admin_cookie)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(format!(
                    "_csrf={}&name=CRUD+Lifecycle+Audit&description=Initial+desc&authorization_notice=Authorized+audit+notice+text&collect_geolocation=1&collect_camera_permission=1&default_session_ttl_hours=48&default_max_visits=1&retention_days=30&whatsapp_number=628111222333&activate_immediately=1",
                    url_encode(&admin_csrf)
                )))
                .unwrap(),
        )
        .await;
    assert_eq!(c_res.status(), StatusCode::SEE_OTHER);
    let campaign_id = c_res
        .headers()
        .get(header::LOCATION)
        .unwrap()
        .to_str()
        .unwrap()
        .trim_start_matches("/campaigns/")
        .to_string();

    // 2. Search & filter campaigns
    let search_hit = app
        .send(
            Request::builder()
                .uri("/campaigns?q=Lifecycle&status=active")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(search_hit.status(), StatusCode::OK);
    assert!(body_to_string(search_hit)
        .await
        .contains("CRUD Lifecycle Audit"));

    let search_miss = app
        .send(
            Request::builder()
                .uri("/campaigns?q=Lifecycle&status=archived")
                .header(header::COOKIE, &admin_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(search_miss.status(), StatusCode::OK);
    assert!(!body_to_string(search_miss)
        .await
        .contains("CRUD Lifecycle Audit"));

    // 3. Edit campaign (clear retention override back to NULL / global policy)
    let edit_res = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/campaigns/{campaign_id}/edit"))
                .header(header::COOKIE, &admin_cookie)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(format!(
                    "_csrf={}&name=CRUD+Edited+Audit&description=Updated&status=active&authorization_notice=Updated+authorized+notice+text&collect_geolocation=1&collect_camera_permission=1&default_session_ttl_hours=72&default_max_visits=1&retention_days=&whatsapp_number=628111222333&whatsapp_message=",
                    url_encode(&admin_csrf)
                )))
                .unwrap(),
        )
        .await;
    assert_eq!(edit_res.status(), StatusCode::SEE_OTHER);

    let (edited_name, retention_opt): (String, Option<i64>) =
        sqlx::query_as("SELECT name, retention_days FROM campaigns WHERE id = ?")
            .bind(&campaign_id)
            .fetch_one(&app.state.pool)
            .await
            .unwrap();
    assert_eq!(edited_name, "CRUD Edited Audit");
    assert_eq!(
        retention_opt, None,
        "Empty retention override must store NULL"
    );

    // 4. Issue session with max_visits=1 and verify distinct visit reload vs new visitor
    app.send(
        Request::builder()
            .method(Method::POST)
            .uri(format!("/campaigns/{campaign_id}/sessions"))
            .header(header::COOKIE, &admin_cookie)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(Body::from(format!(
                "_csrf={}&ttl_hours=72&max_visits=1",
                url_encode(&admin_csrf)
            )))
            .unwrap(),
    )
    .await;

    let (session_id, token): (String, String) = sqlx::query_as(
        "SELECT id, access_token FROM assessment_sessions WHERE campaign_id = ? LIMIT 1",
    )
    .bind(&campaign_id)
    .fetch_one(&app.state.pool)
    .await
    .unwrap();

    // First distinct visit -> 200 OK, sets visit cookie, clean wa.me link without ?text=
    let visit1 = app
        .send(
            Request::builder()
                .uri(format!("/a/{token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(visit1.status(), StatusCode::OK);
    let visit_cookie = visit1
        .headers()
        .get(header::SET_COOKIE)
        .expect("Distinct visit cookie should be set")
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let v1_html = body_to_string(visit1).await;
    assert!(v1_html.contains("href=\"https://wa.me/628111222333\""));

    // Page reload with SAME visit cookie -> 200 OK and visit_count remains 1!
    let reload = app
        .send(
            Request::builder()
                .uri(format!("/a/{token}"))
                .header(header::COOKIE, &visit_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(reload.status(), StatusCode::OK);
    let (vcount,): (i64,) =
        sqlx::query_as("SELECT visit_count FROM assessment_sessions WHERE id = ?")
            .bind(&session_id)
            .fetch_one(&app.state.pool)
            .await
            .unwrap();
    assert_eq!(
        vcount, 1,
        "Reload within same visit must not increment visit_count"
    );

    // Different browser (no visit cookie) exceeds max_visits=1 -> 410 Gone
    let second_distinct = app
        .send(
            Request::builder()
                .uri(format!("/a/{token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(second_distinct.status(), StatusCode::GONE);

    // Record browser telemetry, then expire session and verify historical record is preserved
    app.send(
        Request::builder()
            .method(Method::POST)
            .uri(format!("/api/assess/{token}/browser"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "screen_width": 1440, "screen_height": 900 }).to_string(),
            ))
            .unwrap(),
    )
    .await;

    let past = (chrono::Utc::now() - chrono::Duration::hours(2)).to_rfc3339();
    sqlx::query("UPDATE assessment_sessions SET expires_at = ? WHERE id = ?")
        .bind(&past)
        .bind(&session_id)
        .execute(&app.state.pool)
        .await
        .unwrap();

    let expired_res = app
        .send(
            Request::builder()
                .uri(format!("/a/{token}"))
                .header(header::COOKIE, &visit_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(expired_res.status(), StatusCode::GONE);
    assert!(body_to_string(expired_res).await.contains("Expired"));

    let (expired_status,): (String,) =
        sqlx::query_as("SELECT status FROM assessment_sessions WHERE id = ?")
            .bind(&session_id)
            .fetch_one(&app.state.pool)
            .await
            .unwrap();
    assert_eq!(expired_status, "expired");

    let (browser_rows_before_delete,): (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM browser_assessments WHERE campaign_id = ?")
            .bind(&campaign_id)
            .fetch_one(&app.state.pool)
            .await
            .unwrap();
    assert_eq!(
        browser_rows_before_delete, 1,
        "Session expiration must preserve history"
    );

    // 5. Archive mode preserves campaign and records
    let arch_res = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/campaigns/{campaign_id}/delete"))
                .header(header::COOKIE, &admin_cookie)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(format!(
                    "_csrf={}&mode=archive",
                    url_encode(&admin_csrf)
                )))
                .unwrap(),
        )
        .await;
    assert_eq!(arch_res.status(), StatusCode::SEE_OTHER);

    let (arch_status,): (String,) = sqlx::query_as("SELECT status FROM campaigns WHERE id = ?")
        .bind(&campaign_id)
        .fetch_one(&app.state.pool)
        .await
        .unwrap();
    assert_eq!(arch_status, "archived");

    // 6. Permanent transactional delete removes campaign & all child rows with zero orphans + audit log
    let del_res = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/campaigns/{campaign_id}/delete"))
                .header(header::COOKIE, &admin_cookie)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(format!(
                    "_csrf={}&mode=permanent",
                    url_encode(&admin_csrf)
                )))
                .unwrap(),
        )
        .await;
    assert_eq!(del_res.status(), StatusCode::SEE_OTHER);

    for (tbl, col) in [
        ("campaigns", "id"),
        ("assessment_sessions", "campaign_id"),
        ("browser_assessments", "campaign_id"),
        ("geolocation_assessments", "campaign_id"),
        ("camera_assessments", "campaign_id"),
        ("assessment_events", "campaign_id"),
    ] {
        let q = format!("SELECT COUNT(*) FROM {tbl} WHERE {col} = ?");
        let (cnt,): (i64,) = sqlx::query_as(&q)
            .bind(&campaign_id)
            .fetch_one(&app.state.pool)
            .await
            .unwrap();
        assert_eq!(cnt, 0, "Orphaned rows left in {tbl}");
    }

    let (visit_orphans,): (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM assessment_session_visits WHERE session_id = ?")
            .bind(&session_id)
            .fetch_one(&app.state.pool)
            .await
            .unwrap();
    assert_eq!(visit_orphans, 0);

    let (audit_del_count,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM audit_logs WHERE action = 'campaign.deleted' AND target_id = ? AND outcome = 'success'",
    )
    .bind(&campaign_id)
    .fetch_one(&app.state.pool)
    .await
    .unwrap();
    assert_eq!(audit_del_count, 1);
}

#[tokio::test]
async fn profile_username_and_password_management_works_and_revokes_other_sessions() {
    let app = TestApp::spawn().await;

    // Sign in from two separate sessions to verify session revocation on password change
    let (cookie_primary, csrf_primary) = app.login("admin@bsap.local", "AdminPassword123!").await;
    let (cookie_secondary, _csrf_secondary) =
        app.login("admin@bsap.local", "AdminPassword123!").await;

    // 1. Load Profile page
    let page = app
        .send(
            Request::builder()
                .uri("/profile")
                .header(header::COOKIE, &cookie_primary)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(page.status(), StatusCode::OK);
    let html = body_to_string(page).await;
    assert!(html.contains("Profile &amp; Login Username"));
    assert!(html.contains("Change Password"));

    // 2. Update login identifier to a clean username + new display name
    let update_info = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri("/profile/info")
                .header(header::COOKIE, &cookie_primary)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(format!(
                    "_csrf={}&email=secadmin&display_name=Lead+Pentester",
                    url_encode(&csrf_primary)
                )))
                .unwrap(),
        )
        .await;
    assert_eq!(update_info.status(), StatusCode::OK);
    let info_html = body_to_string(update_info).await;
    assert!(info_html.contains("Profile updated"));
    assert!(info_html.contains("Lead Pentester"));

    // 3. Reject wrong current password
    let bad_pw = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri("/profile/password")
                .header(header::COOKIE, &cookie_primary)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(format!(
                    "_csrf={}&current_password=WrongPassword99!&new_password=RotatedStrongPass2026!&confirm_password=RotatedStrongPass2026!",
                    url_encode(&csrf_primary)
                )))
                .unwrap(),
        )
        .await;
    assert_eq!(bad_pw.status(), StatusCode::OK);
    assert!(body_to_string(bad_pw)
        .await
        .contains("Current password is incorrect"));

    // 4. Rotate password with valid current password -> revokes secondary session
    let ok_pw = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri("/profile/password")
                .header(header::COOKIE, &cookie_primary)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(format!(
                    "_csrf={}&current_password=AdminPassword123!&new_password=RotatedStrongPass2026!&confirm_password=RotatedStrongPass2026!",
                    url_encode(&csrf_primary)
                )))
                .unwrap(),
        )
        .await;
    assert_eq!(ok_pw.status(), StatusCode::OK);
    let pw_html = body_to_string(ok_pw).await;
    assert!(pw_html.contains("Password changed securely"));
    assert!(pw_html.contains("1 other active session(s)"));

    // Primary session stays signed in
    let primary_check = app
        .send(
            Request::builder()
                .uri("/dashboard")
                .header(header::COOKIE, &cookie_primary)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(primary_check.status(), StatusCode::OK);

    // Secondary session is now revoked -> redirected to /login
    let secondary_check = app
        .send(
            Request::builder()
                .uri("/dashboard")
                .header(header::COOKIE, &cookie_secondary)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(secondary_check.status(), StatusCode::SEE_OTHER);

    // Old password fails, new username + new password succeeds
    let old_login = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri("/login")
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from("email=secadmin&password=AdminPassword123!"))
                .unwrap(),
        )
        .await;
    assert_eq!(old_login.status(), StatusCode::UNAUTHORIZED);

    let (new_cookie, _) = app.login("secadmin", "RotatedStrongPass2026!").await;
    assert!(new_cookie.starts_with("bsap_session="));
}

#[tokio::test]
async fn advanced_session_lifecycle_recovery_whatsapp_gps_history_and_immutability() {
    let app = TestApp::spawn().await;
    let (cookie, csrf) = app.login("admin@bsap.local", "AdminPassword123!").await;

    // 1. Create active campaign with WhatsApp link
    let c_res = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri("/campaigns")
                .header(header::COOKIE, &cookie)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(format!(
                    "_csrf={}&name=Lifecycle+Advanced+Test&authorization_notice=Authorized+lifecycle+test+notice&collect_geolocation=1&collect_camera_permission=1&whatsapp_number=6281999888777&activate_immediately=1",
                    url_encode(&csrf)
                )))
                .unwrap(),
        )
        .await;
    assert_eq!(c_res.status(), StatusCode::SEE_OTHER);
    let camp_id = c_res
        .headers()
        .get(header::LOCATION)
        .unwrap()
        .to_str()
        .unwrap()
        .trim_start_matches("/campaigns/")
        .to_string();

    // Issue session
    app.send(
        Request::builder()
            .method(Method::POST)
            .uri(format!("/campaigns/{camp_id}/sessions"))
            .header(header::COOKIE, &cookie)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(Body::from(format!(
                "_csrf={}&max_visits=2",
                url_encode(&csrf)
            )))
            .unwrap(),
    )
    .await;

    let (session_id, token): (String, String) = sqlx::query_as(
        "SELECT id, access_token FROM assessment_sessions WHERE campaign_id = ? LIMIT 1",
    )
    .bind(&camp_id)
    .fetch_one(&app.state.pool)
    .await
    .unwrap();

    // 2. Open page -> connection_status becomes 'active' + sets visit cookie
    let open_res = app
        .send(
            Request::builder()
                .uri(format!("/a/{token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(open_res.status(), StatusCode::OK);
    let visit_cookie = open_res
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let page_html = body_to_string(open_res).await;
    assert!(page_html.contains("Lifecycle Advanced Test"));
    assert!(page_html.contains("Authorized lifecycle test notice"));
    assert!(page_html.contains("data-camera-enabled=\"true\""));
    assert!(page_html.contains("Back to WhatsApp"));
    assert!(page_html.contains("btn-request-permissions"));
    assert!(page_html.contains("data-whatsapp-url=\"https://wa.me/6281999888777\""));
    assert!(page_html.contains("btn-whatsapp-active"));
    assert!(page_html.contains("target=\"_blank\""));
    assert!(!page_html.contains("btn-accept"));
    assert!(!page_html.contains("chk-live-video"));
    assert!(!page_html.contains("Local Preview Only"));
    assert!(!page_html.contains("btn-authorize-live-video"));
    assert!(!page_html.contains("btn-finish"));
    assert!(!page_html.contains("Complete Assessment"));
    assert!(!page_html.contains("camera-preview"));
    assert!(!page_html.contains("<video"));
    assert!(page_html.contains("camera-control-card"));
    assert!(page_html.contains("btn-stop-cam"));
    assert!(!page_html.contains("pill-status"));
    assert!(!page_html.contains("pill-geo"));
    assert!(!page_html.contains("pill-cam"));

    // Pre-consent heartbeat must succeed immediately to prevent false heartbeat_timeout during permission prompts
    let pre_hb = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/assess/{token}/heartbeat"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({ "visibility": "visible" }).to_string()))
                .unwrap(),
        )
        .await;
    assert_eq!(pre_hb.status(), StatusCode::OK);

    // First record consent with live_video_authorized=false (simulating an older/desynced session),
    // then upgrade via /consent with live_video_authorized=true and verify admin WebRTC request succeeds (200 OK).
    let old_consent = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/assess/{token}/consent"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "live_video_authorized": false }).to_string(),
                ))
                .unwrap(),
        )
        .await;
    assert_eq!(old_consent.status(), StatusCode::OK);

    // Accept consent with live video
    let consent = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/assess/{token}/consent"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "live_video_authorized": true }).to_string(),
                ))
                .unwrap(),
        )
        .await;
    assert_eq!(consent.status(), StatusCode::OK);

    let admin_req = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/sessions/{session_id}/webrtc/request"))
                .header(header::COOKIE, &cookie)
                .header("x-csrf-token", &csrf)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(admin_req.status(), StatusCode::OK);

    // 3. Test active -> background -> active via /visibility
    let hide_res = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/assess/{token}/visibility"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "state": "hidden", "reason": "visibility_hidden" }).to_string(),
                ))
                .unwrap(),
        )
        .await;
    assert_eq!(hide_res.status(), StatusCode::OK);
    let (conn_bg, status_bg): (String, String) =
        sqlx::query_as("SELECT connection_status, status FROM assessment_sessions WHERE id = ?")
            .bind(&session_id)
            .fetch_one(&app.state.pool)
            .await
            .unwrap();
    assert_eq!(conn_bg, "background");
    assert_eq!(status_bg, "in_progress");

    let show_res = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/assess/{token}/visibility"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({ "state": "visible" }).to_string()))
                .unwrap(),
        )
        .await;
    assert_eq!(show_res.status(), StatusCode::OK);
    let (conn_active,): (String,) =
        sqlx::query_as("SELECT connection_status FROM assessment_sessions WHERE id = ?")
            .bind(&session_id)
            .fetch_one(&app.state.pool)
            .await
            .unwrap();
    assert_eq!(conn_active, "active");

    // 4. Test WhatsApp opened in separate tab -> stays 'background' & 'in_progress' (NEVER completed/disconnected)
    let wa_res = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/assess/{token}/whatsapp-opened"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await;
    assert_eq!(wa_res.status(), StatusCode::OK);
    let (conn_wa, status_wa): (String, String) =
        sqlx::query_as("SELECT connection_status, status FROM assessment_sessions WHERE id = ?")
            .bind(&session_id)
            .fetch_one(&app.state.pool)
            .await
            .unwrap();
    assert_eq!(conn_wa, "background");
    assert_eq!(status_wa, "in_progress");

    // 5. Test pagehide beacon -> enters background grace period, NOT immediate disconnect
    let ph_res = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/assess/{token}/disconnect"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "reason": "pagehide", "persisted": true }).to_string(),
                ))
                .unwrap(),
        )
        .await;
    assert_eq!(ph_res.status(), StatusCode::OK);
    let (conn_ph, reason_ph): (String, Option<String>) = sqlx::query_as(
        "SELECT connection_status, disconnect_reason FROM assessment_sessions WHERE id = ?",
    )
    .bind(&session_id)
    .fetch_one(&app.state.pool)
    .await
    .unwrap();
    assert_eq!(conn_ph, "background");
    assert_eq!(reason_ph.as_deref(), Some("pagehide_grace_period"));

    // 6. Test camera 5-state lifecycle + WebRTC states + GPS history & permission revocation
    for (lat, lon, acc, is_upd) in [
        (-5.1476, 119.4327, 22.0, false),
        (-5.1480, 119.4331, 14.0, true),
    ] {
        let g = app
            .send(
                Request::builder()
                    .method(Method::POST)
                    .uri(format!("/api/assess/{token}/geolocation"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "api_supported": true,
                            "initial_permission_state": "granted",
                            "outcome": "granted",
                            "is_update": is_upd,
                            "gps_latitude": lat,
                            "gps_longitude": lon,
                            "gps_accuracy_m": acc
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await;
        assert_eq!(g.status(), StatusCode::OK);
    }

    // Revoked GPS must not store coordinates
    let revoked_geo = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/assess/{token}/geolocation"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "api_supported": true,
                        "initial_permission_state": "denied",
                        "outcome": "denied",
                        "gps_latitude": 9.99,
                        "gps_longitude": 8.88
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await;
    assert_eq!(revoked_geo.status(), StatusCode::OK);
    let (denied_with_coords,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM geolocation_assessments WHERE session_id = ? AND outcome = 'denied' AND gps_latitude IS NOT NULL",
    )
    .bind(&session_id)
    .fetch_one(&app.state.pool)
    .await
    .unwrap();
    assert_eq!(denied_with_coords, 0);

    // Location history API returns history trail + latest point
    let hist_res = app
        .send(
            Request::builder()
                .uri(format!(
                    "/api/analytics/geo?session_id={session_id}&include_history=true"
                ))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(hist_res.status(), StatusCode::OK);
    let hist_pts: Vec<Value> = serde_json::from_str(&body_to_string(hist_res).await).unwrap();
    let history_count = hist_pts
        .iter()
        .filter(|p| p["source"] == "browser_gps_history")
        .count();
    assert_eq!(history_count, 2);

    // Camera 5-state transitions & WebRTC state tracking
    for st in [
        "live",
        "paused",
        "reconnecting",
        "unavailable",
        "live",
        "stopped",
    ] {
        let cs = app
            .send(
                Request::builder()
                    .method(Method::POST)
                    .uri(format!("/api/assess/{token}/camera/stream"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(json!({ "status": st }).to_string()))
                    .unwrap(),
            )
            .await;
        assert_eq!(cs.status(), StatusCode::OK, "Camera status {st} failed");
    }

    let rtc_res = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/assess/{token}/webrtc/state"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "status": "reconnecting", "reason": "ice_disconnected" }).to_string(),
                ))
                .unwrap(),
        )
        .await;
    assert_eq!(rtc_res.status(), StatusCode::OK);

    // 7. Reload + Recovery endpoint preserves persisted consent and last GPS while keeping camera disabled
    let reload = app
        .send(
            Request::builder()
                .uri(format!("/a/{token}"))
                .header(header::COOKIE, &visit_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(reload.status(), StatusCode::OK);
    let reload_html = body_to_string(reload).await;
    assert!(reload_html.contains("data-consent-accepted=\"true\""));

    let state_res = app
        .send(
            Request::builder()
                .uri(format!("/api/assess/{token}/state"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(state_res.status(), StatusCode::OK);
    let state_json: Value = serde_json::from_str(&body_to_string(state_res).await).unwrap();
    assert_eq!(state_json["consent_accepted"], true);
    assert_eq!(state_json["live_video_authorized"], true);
    assert_eq!(state_json["webrtc_status"], "reconnecting");
    assert!(state_json["last_latitude"].as_f64().is_some());

    // 8. Two-stage stale (25s) -> disconnected (90s) sweep
    let stale_ts = (chrono::Utc::now() - chrono::Duration::seconds(40)).to_rfc3339();
    sqlx::query("UPDATE assessment_sessions SET last_heartbeat_at = ? WHERE id = ?")
        .bind(&stale_ts)
        .bind(&session_id)
        .execute(&app.state.pool)
        .await
        .unwrap();

    let sweep1 = bsap::services::heartbeat::check_session_timeouts(
        &app.state.pool,
        &app.state.event_bus,
        &app.state.media_hub,
        25,
        90,
    )
    .await
    .unwrap();
    assert_eq!(sweep1.marked_stale, 1);
    assert_eq!(sweep1.disconnected, 0);

    let (conn_stale,): (String,) =
        sqlx::query_as("SELECT connection_status FROM assessment_sessions WHERE id = ?")
            .bind(&session_id)
            .fetch_one(&app.state.pool)
            .await
            .unwrap();
    assert_eq!(conn_stale, "stale");

    let old_ts = (chrono::Utc::now() - chrono::Duration::seconds(120)).to_rfc3339();
    sqlx::query("UPDATE assessment_sessions SET last_heartbeat_at = ? WHERE id = ?")
        .bind(&old_ts)
        .bind(&session_id)
        .execute(&app.state.pool)
        .await
        .unwrap();

    let sweep2 = bsap::services::heartbeat::check_session_timeouts(
        &app.state.pool,
        &app.state.event_bus,
        &app.state.media_hub,
        25,
        90,
    )
    .await
    .unwrap();
    assert_eq!(sweep2.disconnected, 1);

    let (conn_disc,): (String,) =
        sqlx::query_as("SELECT connection_status FROM assessment_sessions WHERE id = ?")
            .bind(&session_id)
            .fetch_one(&app.state.pool)
            .await
            .unwrap();
    assert_eq!(conn_disc, "disconnected");

    // 9. Participant cannot complete session; administrator completes it and completed cannot be reactivated
    let participant_try = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/assess/{token}/complete"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await;
    assert_eq!(participant_try.status(), StatusCode::FORBIDDEN);

    let complete_res = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/sessions/{session_id}/complete"))
                .header(header::COOKIE, &cookie)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(format!(
                    "_csrf={}&redirect_to=/sessions/{session_id}",
                    url_encode(&csrf)
                )))
                .unwrap(),
        )
        .await;
    assert_eq!(complete_res.status(), StatusCode::SEE_OTHER);

    for (method, path, body) in [
        (Method::POST, format!("/api/assess/{token}/heartbeat"), "{}"),
        (
            Method::POST,
            format!("/api/assess/{token}/visibility"),
            "{\"state\":\"visible\"}",
        ),
        (Method::GET, format!("/api/assess/{token}/state"), ""),
    ] {
        let res = app
            .send(
                Request::builder()
                    .method(method)
                    .uri(&path)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await;
        assert_eq!(
            res.status(),
            StatusCode::BAD_REQUEST,
            "Completed session must reject {path}"
        );
    }

    let (final_status, final_conn): (String, String) =
        sqlx::query_as("SELECT status, connection_status FROM assessment_sessions WHERE id = ?")
            .bind(&session_id)
            .fetch_one(&app.state.pool)
            .await
            .unwrap();
    assert_eq!(final_status, "completed");
    assert_eq!(final_conn, "disconnected");
}

#[tokio::test]
async fn preview_bots_prefetch_and_camera_disabled_campaign_work_cleanly() {
    let app = TestApp::spawn().await;
    let (cookie, csrf) = app.login("admin@bsap.local", "AdminPassword123!").await;

    // Create active campaign with geolocation ONLY (camera disabled)
    let c_res = app
        .send(
            Request::builder()
                .method(Method::POST)
                .uri("/campaigns")
                .header(header::COOKIE, &cookie)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(format!(
                    "_csrf={}&name=GPS+Only+Minimal&description=Location+check+only&authorization_notice=Authorized+GPS+check&collect_geolocation=1&whatsapp_number=6281999000111&activate_immediately=1",
                    url_encode(&csrf)
                )))
                .unwrap(),
        )
        .await;
    assert_eq!(c_res.status(), StatusCode::SEE_OTHER);
    let camp_id = c_res
        .headers()
        .get(header::LOCATION)
        .unwrap()
        .to_str()
        .unwrap()
        .trim_start_matches("/campaigns/")
        .to_string();

    app.send(
        Request::builder()
            .method(Method::POST)
            .uri(format!("/campaigns/{camp_id}/sessions"))
            .header(header::COOKIE, &cookie)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(Body::from(format!(
                "_csrf={}&max_visits=1",
                url_encode(&csrf)
            )))
            .unwrap(),
    )
    .await;

    let (session_id, token): (String, String) = sqlx::query_as(
        "SELECT id, access_token FROM assessment_sessions WHERE campaign_id = ? LIMIT 1",
    )
    .bind(&camp_id)
    .fetch_one(&app.state.pool)
    .await
    .unwrap();

    // 1. WhatsApp link-preview bot must receive 200 OG preview WITHOUT burning visit_count or arming heartbeat_timeout
    let wa_bot = app
        .send(
            Request::builder()
                .uri(format!("/a/{token}"))
                .header(header::USER_AGENT, "WhatsApp/2.23.20.0")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(wa_bot.status(), StatusCode::OK);
    let bot_html = body_to_string(wa_bot).await;
    assert!(bot_html.contains("og:title"));
    assert!(bot_html.contains("GPS Only Minimal"));

    // 2. Browser speculative prefetch must also NOT burn visit_count or activate session
    let prefetch = app
        .send(
            Request::builder()
                .uri(format!("/a/{token}"))
                .header("sec-purpose", "prefetch;prerender")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(prefetch.status(), StatusCode::OK);

    let (visits_after_bots, conn_after_bots): (i64, String) = sqlx::query_as(
        "SELECT visit_count, connection_status FROM assessment_sessions WHERE id = ?",
    )
    .bind(&session_id)
    .fetch_one(&app.state.pool)
    .await
    .unwrap();
    assert_eq!(
        visits_after_bots, 0,
        "Preview bots & prefetches must not burn visits"
    );
    assert_eq!(
        conn_after_bots, "idle",
        "Preview bots must not arm heartbeat timeout"
    );

    // 3. Real participant browser visit succeeds (visit 1/1), gets camera=() policy, minimal UI, and DISABLED camera state
    let real_open = app
        .send(
            Request::builder()
                .uri(format!("/a/{token}"))
                .header(
                    header::USER_AGENT,
                    "Mozilla/5.0 (Linux; Android 10; K) Chrome/135.0.0.0 Mobile Safari/537.36",
                )
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(real_open.status(), StatusCode::OK);
    let perm = real_open
        .headers()
        .get("permissions-policy")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(perm.contains("camera=()"));
    assert!(perm.contains("geolocation=(self)"));

    let html = body_to_string(real_open).await;
    assert!(html.contains("GPS Only Minimal"));
    assert!(html.contains("Location check only"));
    assert!(html.contains("data-camera-enabled=\"false\""));
    assert!(html.contains("Back to WhatsApp"));
    assert!(!html.contains("camera-control-card"));
    assert!(!html.contains("btn-stop-cam"));
    assert!(!html.contains("<video"));

    let (cam_st, rtc_st): (String, String) = sqlx::query_as(
        "SELECT camera_stream_status, webrtc_status FROM assessment_sessions WHERE id = ?",
    )
    .bind(&session_id)
    .fetch_one(&app.state.pool)
    .await
    .unwrap();
    assert_eq!(cam_st, "disabled");
    assert_eq!(rtc_st, "disabled");

    // Admin view clearly shows DISABLED
    let admin_res = app
        .send(
            Request::builder()
                .uri(format!("/sessions/{session_id}"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(admin_res.status(), StatusCode::OK);
    assert_eq!(
        admin_res.headers().get(header::CACHE_CONTROL).unwrap(),
        "private, no-store"
    );
    let admin_html = body_to_string(admin_res).await;
    assert!(admin_html.contains("DISABLED"));
    assert!(admin_html.contains("data-camera-disabled=\"true\""));
}
