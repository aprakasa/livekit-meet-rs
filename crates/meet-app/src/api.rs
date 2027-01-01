//! The app's side of LiveKit Meet's API.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use reqwest::{Client, RequestBuilder};
use tokio::runtime::Handle;

use meet_core::ConnectionDetails;

use crate::server;

/// What the screens need from the outside world.
#[derive(Clone)]
pub struct Services {
    pub runtime: Handle,
    /// The LiveKit Meet server's address, also used for meeting links.
    pub api_url: String,
    http: Client,
}

impl Services {
    pub fn new(runtime: Handle) -> Self {
        Self {
            runtime,
            api_url: server::load(),
            http: Client::new(),
        }
    }

    /// The same services with another LiveKit Meet server, for a single meeting.
    pub fn on_server(&self, server: &str) -> Self {
        Self {
            api_url: server.to_owned(),
            ..self.clone()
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

    /// Starts or stops the recording of `room`, if the server offers that.
    pub async fn set_recording(&self, on: bool, room: &str) -> Result<()> {
        let action = if on { "record/start" } else { "record/stop" };
        let request = self.http.get(self.endpoint(action));
        self.send(request.query(&[("roomName", room)])).await?;
        Ok(())
    }

    fn endpoint(&self, path: &str) -> String {
        format!("{}/api/{path}", self.api_url)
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
    use std::thread::{self, JoinHandle};

    use futures::executor::block_on;
    use tokio::runtime::Runtime;

    use super::*;

    /// Answers a single request, which the thread returns, and serves as the API of
    /// the returned services.
    fn services(runtime: &Runtime, status: &str, body: &str) -> (Services, JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("binds");
        let api_url = format!("http://{}", listener.local_addr().expect("has an address"));
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let request = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accepts");
            let mut request = [0; 4096];
            let length = stream.read(&mut request).expect("reads");
            stream.write_all(response.as_bytes()).expect("answers");
            String::from_utf8_lossy(&request[..length]).into_owned()
        });
        let services = Services {
            runtime: runtime.handle().clone(),
            api_url,
            http: Client::new(),
        };
        (services, request)
    }

    #[test]
    fn connection_details_should_work_outside_of_tokio() {
        let runtime = Runtime::new().expect("starts");
        let body = r#"{"serverUrl":"wss://x","roomName":"r","participantName":"p","participantToken":"t"}"#;
        let (services, _) = services(&runtime, "200 OK", body);
        let details = block_on(services.connection_details("r", "p"));
        assert_eq!(details.expect("succeeds").participant_token, "t");
    }

    #[test]
    fn on_server_should_send_requests_to_that_server_only() {
        let runtime = Runtime::new().expect("starts");
        let (meeting, request) = services(&runtime, "200 OK", "");
        let usual = Services {
            api_url: "http://usual.invalid".to_owned(),
            ..meeting.clone()
        };
        let services = usual.on_server(&meeting.api_url);
        block_on(services.set_recording(true, "r")).expect("succeeds");
        let request = request.join().expect("answers");
        assert!(request.starts_with("GET /api/record/start"), "{request}");
        assert_eq!(usual.api_url, "http://usual.invalid");
    }

    #[test]
    fn set_recording_should_name_the_room_as_the_web_app_does() {
        let runtime = Runtime::new().expect("starts");
        let (services, request) = services(&runtime, "200 OK", "");
        block_on(services.set_recording(true, "my room")).expect("succeeds");
        let request = request.join().expect("answers");
        assert!(
            request.starts_with("GET /api/record/start?roomName=my+room "),
            "{request}"
        );
    }

    #[test]
    fn set_recording_should_pass_on_the_servers_message() {
        let runtime = Runtime::new().expect("starts");
        let (services, _) = services(
            &runtime,
            "409 Conflict",
            "Meeting is already being recorded",
        );
        let error = block_on(services.set_recording(true, "t")).expect_err("fails");
        assert_eq!(error.to_string(), "Meeting is already being recorded");
    }
}
