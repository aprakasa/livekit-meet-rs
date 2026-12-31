use anyhow::{Context, Result};
use livekit_protocol::S3Upload;
use std::net::SocketAddr;

/// Read from the environment, using the variable names of LiveKit Meet.
#[derive(Clone)]
pub struct Config {
    pub livekit_url: String,
    pub api_key: String,
    pub api_secret: String,
    /// Where recordings go; `None` turns recording off.
    pub recording: Option<S3Upload>,
}

impl Config {
    pub fn from_env() -> Result<Self> {
        Ok(Self {
            livekit_url: required("LIVEKIT_URL")?,
            api_key: required("LIVEKIT_API_KEY")?,
            api_secret: required("LIVEKIT_API_SECRET")?,
            recording: recording_from_env(),
        })
    }
}

/// `MEET_SERVER_ADDR`; loopback by default so that a dev server is not exposed.
pub fn listen_addr() -> Result<SocketAddr> {
    optional("MEET_SERVER_ADDR")
        .as_deref()
        .unwrap_or("127.0.0.1:3000")
        .parse()
        .context("MEET_SERVER_ADDR must look like 127.0.0.1:3000")
}

fn recording_from_env() -> Option<S3Upload> {
    Some(S3Upload {
        access_key: optional("S3_KEY_ID")?,
        secret: optional("S3_KEY_SECRET")?,
        bucket: optional("S3_BUCKET")?,
        endpoint: optional("S3_ENDPOINT").unwrap_or_default(),
        region: optional("S3_REGION").unwrap_or_default(),
        ..Default::default()
    })
}

fn required(name: &str) -> Result<String> {
    optional(name).with_context(|| format!("{name} is not set (see .env.example)"))
}

fn optional(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}
