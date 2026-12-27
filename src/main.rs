mod command;
mod config;
mod db;
mod handlers;
mod message;
mod poll;
mod state;
mod transcribe;
mod view;

use std::{
    fs,
    net::{Ipv4Addr, SocketAddr},
    sync::Arc,
};

use axum::{
    Router, middleware,
    routing::{get, post},
};
use if_addrs::{IfAddr, get_if_addrs};
use mdns_sd::{ServiceDaemon, ServiceInfo};
use tokio::net::TcpListener;

use crate::{
    command::codex::Codex, config::Config, db::sqlite::Sqlite, poll::telegram::Telegram,
    state::AppState, transcribe::faster_whisper::FasterWhisper,
};

pub(crate) type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[tokio::main]
async fn main() -> Result<()> {
    let executable = std::env::current_exe()?;
    let config = Config::load(&executable)?;
    let hostname = config.hostname;
    tracing_subscriber::fmt()
        .with_max_level(config.log_level)
        .with_writer(std::io::stderr)
        .try_init()?;

    fs::create_dir_all(&config.data_dir)?;
    let database = Arc::new(Sqlite::open(&config.data_dir.join("workout.sqlite3"))?);
    let state = Arc::new(AppState {
        database: database.clone(),
        poller: Telegram::new(config.telegram.bot_token, config.telegram.chat_id)?,
        transcriber: FasterWhisper {
            python: config.faster_whisper.python_bin,
            model: config.faster_whisper.model_dir,
        },
        builder: Codex {
            bin: config.codex.bin,
            model: config.codex.model,
            reasoning_effort: config.codex.reasoning_effort,
            work_dir: config.data_dir.join("tmp"),
            database,
        },
    });
    let address = SocketAddr::from((local_ipv4()?, 3000));
    let listener = TcpListener::bind(address)
        .await
        .map_err(|error| format!("could not listen on {address}: {error}"))?;
    let changes = Router::new()
        .route("/sync", post(handlers::sync::sync))
        .route("/exercises/{id}/edit", post(handlers::exercise::update))
        .route("/exercises/{id}/delete", post(handlers::exercise::delete))
        .route("/lifts/{id}/edit", post(handlers::lift::update))
        .route("/lifts/{id}/notes", post(handlers::lift::save_note))
        .route("/lifts/{id}/delete", post(handlers::lift::delete))
        .route_layer(middleware::from_fn_with_state(
            hostname.clone(),
            handlers::check_origin,
        ));
    let app = Router::new()
        .route("/", get(handlers::home::show))
        .route("/charts.js", get(handlers::home::script))
        .route("/lifts", get(handlers::lift::list))
        .route("/progress", get(handlers::lift::progress))
        .merge(changes)
        .with_state(state);
    tracing::info!(%address, "HTTP server listening");
    let mdns = hostname.filter(|_| !address.ip().is_loopback()).and_then(|hostname| {
        let service = ServiceInfo::new(
            "_http._tcp.local.",
            &hostname,
            &format!("{hostname}."),
            address.ip(),
            address.port(),
            &[] as &[(&str, &str)],
        );
        let result = service.and_then(|service| {
            let daemon = ServiceDaemon::new()?;
            if let Err(error) = daemon.register(service) {
                let _ = daemon.shutdown();
                return Err(error);
            }
            Ok(daemon)
        });
        match result {
            Ok(daemon) => {
                tracing::info!(url = %format_args!("http://{hostname}:{}/", address.port()), "Publishing dashboard via mDNS");
                Some(daemon)
            }
            Err(error) => {
                tracing::warn!(%hostname, %error, "Could not publish the dashboard via mDNS");
                None
            }
        }
    });
    let result = axum::serve(listener, app).await;
    if let Some(daemon) = mdns {
        let _ = daemon.shutdown();
    }
    result?;
    Ok(())
}

fn local_ipv4() -> std::io::Result<Ipv4Addr> {
    Ok(get_if_addrs()?
        .into_iter()
        .filter(|interface| interface.is_oper_up() && !interface.is_loopback())
        .filter_map(|interface| match interface.addr {
            IfAddr::V4(ref address) => Some((address.ip, interface.is_p2p())),
            IfAddr::V6(_) => None,
        })
        .min_by_key(|(ip, is_p2p)| (ip.is_link_local(), *is_p2p, !ip.is_private()))
        .map_or(Ipv4Addr::LOCALHOST, |(ip, _)| ip))
}
