mod admin;
mod app_error;
mod audit_repo;
mod cache;
mod config;
mod db;
mod domain;
mod flag_repo;
mod handlers;
mod http;
mod outbox_repo;
mod service;
mod worker;
mod snapshot;

use std::{error::Error, sync::Arc};

use tokio::signal::unix::{SignalKind, signal};

use crate::{
    cache::FlagCache, http::AppState,
    service::FlagService,
};

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    dotenv::dotenv().ok();

    let config = config::Config::from_env()?;

    let _ = db::init(&config.db_path)?;

    let (waker, wake_rx) = std::sync::mpsc::sync_channel::<()>(1);

    let pool = db::create_pool(&config.db_path)?;
    let service = FlagService::new(pool, waker);
    let cache = Arc::new(FlagCache::new());

    let snapshot = service.load_snapshot()?;
    cache.store(snapshot);

    worker::spawn_outbox_worker(&config.db_path, config.poll_interval, cache, wake_rx)?;

    let state = AppState {
        service: Arc::new(service),
        admin_key: Arc::from(config.admin_key),
    };

    let listener = tokio::net::TcpListener::bind(config.addr).await?;
    println!("FlagEngine listening on {}", listener.local_addr()?);

    axum::serve(listener, http::router(state))
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    Ok(())
}

#[cfg(unix)]
async fn shutdown_signal() {
    let ctrl_c = tokio::signal::ctrl_c();
    let mut sigterm = signal(SignalKind::terminate()).expect("failed to listen for SIGTERM");

    tokio::select! {
        res = ctrl_c => {
            res.expect("failed to listen for ctrl-c")
        }
        _ = sigterm.recv() => {}
    }
}

#[cfg(not(unix))]
async fn shutdown_signal() {
    tokio::signal::ctrl_c()
        .await
        .expect("failed to listen for ctrl-c")
}
