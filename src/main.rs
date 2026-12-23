use std::net::SocketAddr;
use std::process::ExitCode;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tracing_subscriber::EnvFilter;

use bsap::config::AppConfig;
use bsap::{build_application, db, services};

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--healthcheck") {
        let port = std::env::var("APP_PORT")
            .ok()
            .and_then(|v| v.parse::<u16>().ok())
            .unwrap_or(8080);
        return match run_healthcheck(port).await {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => ExitCode::FAILURE,
            Err(err) => {
                eprintln!("Healthcheck error: {err}");
                ExitCode::FAILURE
            }
        };
    }

    init_tracing();

    let config = AppConfig::from_env();
    let bind_addr = config.bind_addr();
    let retention_days = config.default_retention_days;
    let retention_interval = config.retention_interval_secs;
    let stale_after_secs = config.stale_after_secs;
    let disconnect_grace_secs = config.disconnect_grace_secs;

    let (router, state) = match build_application(config).await {
        Ok(app) => app,
        Err(err) => {
            tracing::error!(error = %err, "Failed to initialize application");
            return ExitCode::FAILURE;
        }
    };

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    services::retention::spawn_retention_worker(
        state.pool.clone(),
        retention_days,
        retention_interval,
        shutdown_rx.clone(),
    );
    services::heartbeat::spawn_heartbeat_monitor(
        state.pool.clone(),
        state.event_bus.clone(),
        state.media_hub.clone(),
        stale_after_secs,
        disconnect_grace_secs,
        shutdown_rx,
    );

    let listener = match TcpListener::bind(&bind_addr).await {
        Ok(l) => l,
        Err(err) => {
            tracing::error!(bind_addr = %bind_addr, error = %err, "Failed to bind HTTP listener");
            return ExitCode::FAILURE;
        }
    };

    tracing::info!(
        bind_addr = %bind_addr,
        public_base_url = %state.config.public_base_url,
        "BSAP server listening"
    );

    let serve_result = axum::serve(
        listener,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await;

    let _ = shutdown_tx.send(true);
    db::checkpoint_and_close(&state.pool).await;

    match serve_result {
        Ok(()) => {
            tracing::info!("BSAP server shut down cleanly");
            ExitCode::SUCCESS
        }
        Err(err) => {
            tracing::error!(error = %err, "Server terminated with error");
            ExitCode::FAILURE
        }
    }
}

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("bsap=info,tower_http=info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .compact()
        .init();
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sig) => {
                sig.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => tracing::info!("Received SIGINT, initiating graceful shutdown"),
        _ = terminate => tracing::info!("Received SIGTERM, initiating graceful shutdown"),
    }
}

async fn run_healthcheck(port: u16) -> anyhow::Result<bool> {
    let addr = format!("127.0.0.1:{port}");
    let mut stream =
        tokio::time::timeout(Duration::from_secs(3), TcpStream::connect(&addr)).await??;
    let req =
        format!("GET /healthz HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).await?;
    let mut buf = [0u8; 512];
    let n = tokio::time::timeout(Duration::from_secs(3), stream.read(&mut buf)).await??;
    let resp = String::from_utf8_lossy(&buf[..n]);
    Ok(resp.starts_with("HTTP/1.1 200") || resp.starts_with("HTTP/1.0 200"))
}
