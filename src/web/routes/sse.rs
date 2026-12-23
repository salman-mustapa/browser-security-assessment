use std::convert::Infallible;
use std::time::Duration;

use axum::extract::State;
use axum::http::{header, HeaderValue};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use futures_util::stream;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;

use crate::state::AppState;
use crate::web::extractors::AuthUser;

pub async fn sse_stream(
    State(state): State<AppState>,
    AuthUser(_user): AuthUser,
) -> Response {
    let rx = state.event_bus.subscribe();

    // Emit an immediate connected frame so Cloudflare / reverse proxies flush SSE headers right away
    let initial = stream::once(async { Ok::<Event, Infallible>(Event::default().comment("connected")) });

    let updates = BroadcastStream::new(rx).filter_map(|msg| match msg {
        Ok(evt) => {
            let data = serde_json::to_string(&evt).unwrap_or_else(|_| "{}".to_string());
            Some(Ok::<Event, Infallible>(
                Event::default().event("assessment_event").data(data),
            ))
        }
        Err(_) => None,
    });

    let combined = initial.chain(updates);

    let sse = Sse::new(combined).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("keep-alive"),
    );

    let mut res = sse.into_response();
    res.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache, no-transform"),
    );
    res.headers_mut().insert(
        header::HeaderName::from_static("x-accel-buffering"),
        HeaderValue::from_static("no"),
    );
    res
}
