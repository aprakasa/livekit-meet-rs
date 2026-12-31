//! The app's side of `meet-server`'s API.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use reqwest::{Client, RequestBuilder};
use tokio::runtime::Handle;

use meet_core::ConnectionDetails;

const DEFAULT_API_URL: &str = "http://127.0.0.1:3000";

/// What the screens need from the outside world.
#[derive(Clone)]
pub struct Services {
    pub runtime: Handle,
    /// Base URL of `meet-server`, also used for meeting links.
    pub api_url: String,
    http: Client,
}

impl Services {
    pub fn new(runtime: Handle) -> Self {
        Self {
            runtime,
            api_url: std::env::var("MEET_API_URL")
                .ok()
                .filter(|url| !url.is_empty())
                .unwrap_or_else(|| DEFAULT_API_URL.to_owned()),
            http: Client::new(),
        }
    }

    /// Asks the server for a token to join `room` as `name`.
    pub async fn connection_details(&self, room: &str, name: &str) -> Result<ConnectionDetails> {
        let request = self
            .http
            .get(self.endpoint("connection-details"))
            .query(&[("roomName", room), ("participantName", name)]);
        let body = self.send(request).await?;
        serde_json::from_str(&body).context("The Meet server sent an unexpected response")
    }

    /// `token` is the caller's current join token for the room.
    pub async fn set_recording(&self, on: bool, token: &str) -> Result<()> {
        let action = if on { "record/start" } else { "record/stop" };
        self.send(self.http.post(self.endpoint(action)).bearer_auth(token))
            .await?;
        Ok(())
    }

    fn endpoint(&self, path: &str) -> String {
        format!("{}/api/{path}", self.api_url.trim_end_matches('/'))
    }

    /// Runs the whole request on tokio, as GPUI's executor has no reactor.
    async fn send(&self, request: RequestBuilder) -> Result<String> {
        let request = request.timeout(Duration::from_secs(15));
        let exchange = async move {
            let response = request.send().await?;
            Ok::<_, reqwest::Error>((response.status(), response.text().await?))
        };
        let (status, body) = self
            .runtime
            .spawn(exchange)
            .await?
            .with_context(|| format!("Could not reach the Meet server at {}", self.api_url))?;
        if status.is_success() {
            Ok(body)
        } else if body.is_empty() {
            bail!("The Meet server answered with {status}")
        } else {
            bail!(body)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    use futures::executor::block_on;
    use tokio::runtime::Runtime;

    use super::*;

    /// Answers a single request, and serves as the API of the returned services.
    fn services(runtime: &Runtime, status: &str, body: &str) -> Services {
        let listener = TcpListener::bind("127.0.0.1:0").expect("binds");
        let api_url = format!("http://{}", listener.local_addr().expect("has an address"));
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accepts");
            let _ = stream.read(&mut [0; 4096]);
            stream.write_all(response.as_bytes()).expect("answers");
        });
        Services {
            runtime: runtime.handle().clone(),
            api_url,
            http: Client::new(),
        }
    }

    #[test]
    fn connection_details_should_work_outside_of_tokio() {
        let runtime = Runtime::new().expect("starts");
        let body = r#"{"serverUrl":"wss://x","roomName":"r","participantName":"p","participantToken":"t"}"#;
        let details = block_on(services(&runtime, "200 OK", body).connection_details("r", "p"));
        assert_eq!(details.expect("succeeds").participant_token, "t");
    }

    #[test]
    fn set_recording_should_pass_on_the_servers_message() {
        let runtime = Runtime::new().expect("starts");
        let services = services(
            &runtime,
            "409 Conflict",
            "Meeting is already being recorded",
        );
        let error = block_on(services.set_recording(true, "t")).expect_err("fails");
        assert_eq!(error.to_string(), "Meeting is already being recorded");
    }
}
