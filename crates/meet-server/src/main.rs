use anyhow::{Context, Result};

use meet_server::config::{Config, listen_addr};

#[tokio::main]
async fn main() -> Result<()> {
    // Absent in deployments that set real environment variables.
    let _ = dotenvy::dotenv();
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let config = Config::from_env()?;
    let addr = listen_addr()?;
    if config.recording.is_none() {
        log::info!("recording is off: S3_KEY_ID, S3_KEY_SECRET and S3_BUCKET are not all set");
    }

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .with_context(|| format!("could not listen on {addr}"))?;
    log::info!(
        "listening on http://{addr}, LiveKit at {}",
        config.livekit_url
    );
    axum::serve(listener, meet_server::router(config))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
