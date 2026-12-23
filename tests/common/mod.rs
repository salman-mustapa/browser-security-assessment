use std::path::PathBuf;

use axum::body::Body;
use axum::http::{header, Method, Request, Response, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use tower::ServiceExt;

use bsap::build_application;
use bsap::config::AppConfig;
use bsap::state::AppState;

pub struct TestApp {
    pub router: Router,
    pub state: AppState,
}

impl TestApp {
    pub async fn spawn() -> Self {
        let config = AppConfig {
            app_host: "127.0.0.1".into(),
            app_port: 8080,
            public_base_url: "http://localhost:8080".into(),
            database_url: "sqlite::memory:".into(),
            static_dir: PathBuf::from("./static"),
            geoip_city_db_path: None,
            geoip_asn_db_path: None,
            cookie_secure: false,
            trust_proxy_headers: false,
            session_ttl_hours: 12,
            max_failed_logins: 5,
            lockout_minutes: 15,
            bootstrap_admin_email: "admin@bsap.local".into(),
            bootstrap_admin_name: "Test Admin".into(),
            bootstrap_admin_password: "AdminPassword123!".into(),
            default_retention_days: 90,
            retention_interval_secs: 3600,
            stale_after_secs: 25,
            disconnect_grace_secs: 90,
            map_tile_url: "https://tile.openstreetmap.org/{z}/{x}/{y}.png".into(),
            default_whatsapp_number: None,
            default_whatsapp_message: "Hello, I have completed the assessment.".into(),
        };

        let (router, state) = build_application(config)
            .await
            .expect("Failed to build test application");

        Self { router, state }
    }

    pub async fn send(&self, req: Request<Body>) -> Response<Body> {
        self.router
            .clone()
            .oneshot(req)
            .await
            .expect("Router request failed")
    }

    pub async fn login(&self, email: &str, password: &str) -> (String, String) {
        let body = format!(
            "email={}&password={}",
            url_encode(email),
            url_encode(password)
        );
        let req = Request::builder()
            .method(Method::POST)
            .uri("/login")
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(Body::from(body))
            .unwrap();

        let res = self.send(req).await;
        assert_eq!(res.status(), StatusCode::SEE_OTHER, "Login should succeed");

        let set_cookie = res
            .headers()
            .get(header::SET_COOKIE)
            .expect("Missing Set-Cookie")
            .to_str()
            .unwrap()
            .to_string();
        let cookie_pair = set_cookie.split(';').next().unwrap().to_string();

        // Fetch /dashboard to extract CSRF token from meta tag
        let dash_req = Request::builder()
            .method(Method::GET)
            .uri("/dashboard")
            .header(header::COOKIE, &cookie_pair)
            .body(Body::empty())
            .unwrap();
        let dash_res = self.send(dash_req).await;
        assert_eq!(dash_res.status(), StatusCode::OK);
        let html = body_to_string(dash_res).await;
        let marker = "name=\"csrf-token\" content=\"";
        let start = html.find(marker).expect("CSRF meta tag missing") + marker.len();
        let end = html[start..].find('"').unwrap() + start;
        let csrf = html[start..end].to_string();

        (cookie_pair, csrf)
    }
}

pub async fn body_to_string(res: Response<Body>) -> String {
    let bytes = res
        .into_body()
        .collect()
        .await
        .expect("Failed to read body")
        .to_bytes();
    String::from_utf8_lossy(&bytes).to_string()
}

pub fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}
