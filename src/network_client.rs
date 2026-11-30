use std::fmt;
use std::time::Duration;

use crate::protocol::{ApiError, ErrorCode, Request, Response, MAX_MESSAGE_BYTES};

#[derive(Clone)]
pub struct NetworkClient {
    http: reqwest::Client,
    endpoint: reqwest::Url,
}

#[derive(Debug)]
pub struct ClientError {
    pub status: Option<u16>,
    pub code: Option<ErrorCode>,
    pub message: String,
}

impl ClientError {
    fn transport(error: impl ToString) -> Self {
        Self {
            status: None,
            code: None,
            message: error.to_string(),
        }
    }
}

impl fmt::Display for ClientError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.status {
            Some(status) => write!(
                formatter,
                "HTTP {} ({:?}): {}",
                status, self.code, self.message
            ),
            None => write!(formatter, "{}", self.message),
        }
    }
}

impl std::error::Error for ClientError {}

impl NetworkClient {
    pub fn new(base_url: &str) -> Result<Self, ClientError> {
        Self::with_timeout(base_url, Duration::from_secs(10))
    }

    pub fn with_timeout(base_url: &str, timeout: Duration) -> Result<Self, ClientError> {
        let mut endpoint = reqwest::Url::parse(base_url).map_err(ClientError::transport)?;
        if (endpoint.scheme() != "http" && endpoint.scheme() != "https")
            || endpoint.host_str().is_none()
            || endpoint.path() != "/"
            || endpoint.query().is_some()
            || endpoint.fragment().is_some()
            || !endpoint.username().is_empty()
            || endpoint.password().is_some()
        {
            return Err(ClientError::transport(
                "server URL must be an HTTP(S) origin without a path or credentials",
            ));
        }
        endpoint.set_path("/api");
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(3))
            .timeout(timeout)
            .build()
            .map_err(ClientError::transport)?;
        Ok(Self { http, endpoint })
    }

    /// Reuse the connection pool. Mutations are never retried automatically.
    pub async fn request(&self, request: &Request) -> Result<Response, ClientError> {
        let body = serde_json::to_vec(request).map_err(ClientError::transport)?;
        if body.len() > MAX_MESSAGE_BYTES {
            return Err(ClientError::transport("request exceeds message limit"));
        }
        let mut response = self
            .http
            .post(self.endpoint.clone())
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body)
            .send()
            .await
            .map_err(ClientError::transport)?;
        let status = response.status();
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(ClientError::transport)? {
            if chunk.len() > MAX_MESSAGE_BYTES - body.len() {
                return Err(ClientError::transport("response exceeds message limit"));
            }
            body.extend_from_slice(&chunk);
        }
        if !status.is_success() {
            return match serde_json::from_slice::<ApiError>(&body) {
                Ok(error) => Err(ClientError {
                    status: Some(status.as_u16()),
                    code: Some(error.code),
                    message: error.message,
                }),
                Err(_) => Err(ClientError {
                    status: Some(status.as_u16()),
                    code: None,
                    message: String::from_utf8_lossy(&body).into_owned(),
                }),
            };
        }
        serde_json::from_slice(&body).map_err(ClientError::transport)
    }
}
