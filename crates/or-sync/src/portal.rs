//! The portal as the sync loop sees it, and the real one over HTTP.

use std::time::Duration;

use or_store::Lane;
use serde::de::DeserializeOwned;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::wire::{ChangesResponse, ErrorBody, PairRequest, PairResponse, PushRequest, PushResponse};

/// The three requests of protocol.md. Each call is one request and may take as
/// long as the timeouts allow.
pub(crate) trait Portal {
    fn pair(&self, portal_url: &str, request: &PairRequest) -> Result<PairResponse, PortalError>;
    fn upload(&self, portal_url: &str, token: &str, request: &PushRequest) -> Result<PushResponse, PortalError>;
    /// One page of a lane: rows with `rev > since`, lowest first, at most `limit`.
    fn pull(&self, portal_url: &str, token: &str, lane: Lane, since: u64, limit: u32) -> Result<ChangesResponse, PortalError>;
}

/// The rows of the table in protocol.md section 6.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PortalError {
    /// `bad_request`, or a refusal this app does not know: a bug. Carries the portal's message.
    BadRequest(String),
    PairingInvalid,
    Unauthorized(String),
    StreamForked,
    BatchTooLarge,
    UpgradeRequired(String),
    /// With the seconds of `Retry-After`, if the portal sent them.
    RateLimited(Option<u64>),
    /// No usable answer: no network, a timeout, 5xx, or a body that is not the
    /// portal's JSON. `slow`: the request ran out of time or size, so a smaller
    /// one may get through.
    Offline { reason: String, slow: bool },
}

impl PortalError {
    fn offline(reason: impl Into<String>) -> PortalError {
        PortalError::Offline { reason: reason.into(), slow: false }
    }

    /// For the status line.
    pub(crate) fn reason(&self) -> String {
        match self {
            PortalError::BadRequest(message) | PortalError::Unauthorized(message) | PortalError::UpgradeRequired(message) => {
                message.clone()
            }
            PortalError::PairingInvalid => "wrong or expired code".into(),
            PortalError::StreamForked => "the portal holds another history of this tablet".into(),
            PortalError::BatchTooLarge => "the upload is too large".into(),
            PortalError::RateLimited(_) => "the portal asked to wait".into(),
            PortalError::Offline { reason, .. } => reason.clone(),
        }
    }
}

pub(crate) struct Timeouts {
    pub resolve: Duration,
    pub connect: Duration,
    pub send: Duration,
    pub response: Duration,
    pub body: Duration,
    pub overall: Duration,
}

impl Timeouts {
    /// protocol.md section 7.
    pub(crate) const PROTOCOL: Timeouts = Timeouts {
        resolve: Duration::from_secs(5),
        connect: Duration::from_secs(10),
        send: Duration::from_secs(10),
        response: Duration::from_secs(20),
        body: Duration::from_secs(30),
        overall: Duration::from_secs(60),
    };
}

/// A page of 5,000 competitors is about 1.5 MiB once unpacked.
const MAX_BODY_BYTES: u64 = 8 * 1024 * 1024;

pub(crate) struct HttpPortal {
    agent: ureq::Agent,
}

impl HttpPortal {
    pub(crate) fn new(timeouts: Timeouts) -> HttpPortal {
        let config = ureq::Agent::config_builder()
            .timeout_resolve(Some(timeouts.resolve))
            .timeout_connect(Some(timeouts.connect))
            .timeout_send_request(Some(timeouts.send))
            .timeout_send_body(Some(timeouts.send))
            .timeout_recv_response(Some(timeouts.response))
            .timeout_recv_body(Some(timeouts.body))
            .timeout_global(Some(timeouts.overall))
            // A redirect is a captive Wi-Fi page or a proxy, never the portal.
            .max_redirects(0)
            // Every status comes back as a response, so the error body can be read.
            .http_status_as_error(false)
            // Straight to the portal: a proxy variable left in the environment must not reroute the token.
            .proxy(None)
            // The system's TLS and its certificate store (SChannel on Windows).
            .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build())
            .build();
        HttpPortal { agent: config.into() }
    }

    fn answer<T: DeserializeOwned>(result: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<T, PortalError> {
        let mut response = result.map_err(no_answer)?;
        let status = response.status().as_u16();
        let retry_after =
            response.headers().get("retry-after").and_then(|value| value.to_str().ok()).and_then(|text| text.trim().parse().ok());
        let body = response.body_mut().with_config().limit(MAX_BODY_BYTES).read_to_vec().map_err(no_answer)?;
        if (200..300).contains(&status) {
            // Anything else that answers 200 is a captive page or a proxy.
            return serde_json::from_slice(&body).map_err(|_| PortalError::offline("the answer did not come from the portal"));
        }
        let Ok(ErrorBody { error }) = serde_json::from_slice(&body) else {
            return Err(PortalError::offline(format!("the portal answered HTTP {status}")));
        };
        Err(match (status, error.code.as_str()) {
            (400, "pairing_invalid") => PortalError::PairingInvalid,
            (401, "unauthorized") => PortalError::Unauthorized(error.message),
            (409, "stream_forked") => PortalError::StreamForked,
            (413, "batch_too_large") => PortalError::BatchTooLarge,
            (426, "upgrade_required") => PortalError::UpgradeRequired(error.message),
            (429, "rate_limited") => PortalError::RateLimited(retry_after),
            (500.., _) => PortalError::offline(format!("the portal answered HTTP {status}: {}", error.message)),
            _ => PortalError::BadRequest(error.message),
        })
    }
}

/// No response at all.
fn no_answer(error: ureq::Error) -> PortalError {
    let slow = match &error {
        ureq::Error::Timeout(_) | ureq::Error::BodyExceedsLimit(_) => true,
        ureq::Error::Io(io) => matches!(io.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock),
        _ => false,
    };
    PortalError::Offline { reason: error.to_string(), slow }
}

fn endpoint(portal_url: &str, path: &str) -> String {
    format!("{}/api/sync/v1/{path}", portal_url.trim_end_matches('/'))
}

fn bearer(token: &str) -> String {
    format!("Bearer {token}")
}

impl Portal for HttpPortal {
    fn pair(&self, portal_url: &str, request: &PairRequest) -> Result<PairResponse, PortalError> {
        Self::answer(self.agent.post(endpoint(portal_url, "pair")).send_json(request))
    }

    fn upload(&self, portal_url: &str, token: &str, request: &PushRequest) -> Result<PushResponse, PortalError> {
        Self::answer(self.agent.post(endpoint(portal_url, "events")).header("Authorization", bearer(token)).send_json(request))
    }

    fn pull(&self, portal_url: &str, token: &str, lane: Lane, since: u64, limit: u32) -> Result<ChangesResponse, PortalError> {
        let url = endpoint(portal_url, &format!("changes?lane={}&since={since}&limit={limit}", lane.as_str()));
        Self::answer(self.agent.get(url).header("Authorization", bearer(token)).call())
    }
}
