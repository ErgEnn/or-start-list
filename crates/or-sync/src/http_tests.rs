//! The real HTTP client against a server on a local port that answers as told:
//! slowly, wrongly, or not at all. The timeouts are shortened; nothing here
//! leaves the machine.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use or_core::{Change, Row};
use or_store::{Lane, StoreEvent, SyncReader};
use serde_json::json;

use crate::fake::FakePortal;
use crate::plan::Step;
use crate::portal::{HttpPortal, Portal, PortalError, Timeouts};
use crate::tests::{Rig, person, saved};
use crate::wire::{AppInfo, ChangesResponse, PairRequest, PushRequest, PushResponse};
use crate::{Link, Paired, SyncEvent};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../protocol/fixtures");

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!("{FIXTURES}/{name}")).unwrap()
}

/// Each phase a fraction of a second instead of protocol.md's 5 to 60.
fn quick() -> Timeouts {
    Timeouts {
        resolve: Duration::from_millis(500),
        connect: Duration::from_millis(500),
        send: Duration::from_millis(500),
        response: Duration::from_millis(400),
        body: Duration::from_millis(400),
        overall: Duration::from_secs(2),
    }
}

/// Reads one request: the head, and as much body as it announces.
fn read_request(stream: &mut TcpStream) -> String {
    let mut bytes = Vec::new();
    let mut buffer = [0; 4096];
    loop {
        let count = stream.read(&mut buffer).unwrap_or(0);
        bytes.extend(&buffer[..count]);
        let text = String::from_utf8_lossy(&bytes);
        let complete = text.split_once("\r\n\r\n").is_some_and(|(head, body)| {
            let length = |line: &str| line.to_ascii_lowercase().strip_prefix("content-length:")?.trim().parse().ok();
            body.len() >= head.lines().find_map(length).unwrap_or(0)
        });
        if complete || count == 0 {
            return text.into_owned();
        }
    }
}

/// A server that hands each request to `respond`, one at a time. Returns its
/// address and the requests it has read.
fn serve(respond: impl Fn(&str, &mut TcpStream) + Send + 'static) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = requests.clone();
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let request = read_request(&mut stream);
            seen.lock().unwrap().push(request.clone());
            respond(&request, &mut stream);
        }
    });
    (format!("http://{address}"), requests)
}

fn response(status: &str, headers: &str, body: &[u8]) -> Vec<u8> {
    let length = body.len();
    let mut bytes = format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n{headers}\r\n").into_bytes();
    bytes.extend(body);
    bytes
}

/// A server that gives every request the same answer.
fn answering(status: &'static str, headers: &'static str, body: impl Into<Vec<u8>>) -> (String, Arc<Mutex<Vec<String>>>) {
    let body = body.into();
    serve(move |_, stream| drop(stream.write_all(&response(status, headers, &body))))
}

fn heartbeat() -> PushRequest {
    PushRequest {
        stream_id: "0193e5a2-0c1d-7e2f-8a3b-4c5d6e7f8091".into(),
        head_seq: 0,
        sent_at_ms: 0,
        app: AppInfo::this(),
        pending: 0,
        last_error: None,
        events: Vec::new(),
    }
}

fn upload(url: &str, timeouts: Timeouts) -> Result<PushResponse, PortalError> {
    HttpPortal::new(timeouts).upload(url, "ord_test", &heartbeat())
}

/// The request ended as a timeout, within `limit`.
fn assert_gave_up(started: Instant, result: Result<PushResponse, PortalError>, limit: Duration) {
    assert!(matches!(result, Err(PortalError::Offline { slow: true, .. })), "{result:?}");
    assert!(started.elapsed() < limit, "took {:?}", started.elapsed());
}

// ---- time ----

#[test]
fn a_server_that_never_answers_is_given_up_on() {
    let (url, _) = serve(|_, _stream| thread::sleep(Duration::from_secs(5)));
    let started = Instant::now();
    assert_gave_up(started, upload(&url, quick()), Duration::from_millis(1_500));
}

#[test]
fn a_server_that_trickles_is_given_up_on() {
    let trickle = |stream: &mut TcpStream, bytes: &[u8]| {
        for byte in bytes {
            if stream.write_all(&[*byte]).is_err() {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
    };
    let whole = response("200 OK", "", fixture("push.response.json").as_bytes());

    // The head, a byte at a time.
    let bytes = whole.clone();
    let (url, _) = serve(move |_, stream| trickle(stream, &bytes));
    let started = Instant::now();
    assert_gave_up(started, upload(&url, quick()), Duration::from_millis(1_500));

    // The head at once, then the body a byte at a time.
    let bytes = whole.clone();
    let head = whole.len() - fixture("push.response.json").len();
    let (url, _) = serve(move |_, stream| {
        drop(stream.write_all(&bytes[..head]));
        trickle(stream, &bytes[head..]);
    });
    let started = Instant::now();
    assert_gave_up(started, upload(&url, quick()), Duration::from_millis(1_500));

    // Every phase would allow it, the request as a whole does not.
    let patient = Duration::from_secs(30);
    let timeouts = Timeouts {
        resolve: patient,
        connect: patient,
        send: patient,
        response: patient,
        body: patient,
        overall: Duration::from_millis(600),
    };
    let (url, _) = serve(move |_, stream| trickle(stream, &whole));
    let started = Instant::now();
    assert_gave_up(started, upload(&url, timeouts), Duration::from_millis(1_500));
}

#[test]
fn nobody_listening_is_offline_at_once() {
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let started = Instant::now();
    let result = upload(&format!("http://127.0.0.1:{port}"), quick());
    assert!(matches!(result, Err(PortalError::Offline { slow: false, .. })), "{result:?}");
    assert!(started.elapsed() < Duration::from_millis(1_500));
}

// ---- answers that are not the portal's ----

#[test]
fn a_captive_wifi_page_changes_nothing() {
    let pages: [&[u8]; 3] = [b"<html><body>Log in to the Wi-Fi</body></html>", b"{}", b"[]"];
    let served = Mutex::new(pages.into_iter().cycle());
    let (url, requests) = serve(move |_, stream| {
        let page = served.lock().unwrap().next().unwrap();
        drop(stream.write_all(&response("200 OK", "Content-Type: text/html\r\n", page)));
    });
    let mut rig = Rig::open(tempfile::tempdir().unwrap(), HttpPortal::new(quick()), Arc::new(AtomicU64::new(0)));
    rig.pair_by_hand(&url, "ord_test");
    rig.save(saved("1", 500));
    let before = rig.state();

    for _ in pages {
        rig.run(60_000);
        assert_eq!(rig.state(), before);
        let status = rig.status();
        assert_eq!((status.link, status.pending, status.last_ok_ms), (Link::Offline, 1, None));
        assert_eq!(status.last_error.as_deref(), Some("the answer did not come from the portal"));
    }
    assert!(requests.lock().unwrap().len() >= 3);
}

#[test]
fn a_redirect_is_not_followed() {
    let (elsewhere, elsewhere_requests) = answering("200 OK", "", fixture("push.response.json"));
    let location: &'static str = format!("Location: {elsewhere}/login\r\n").leak();
    let (url, requests) = answering("302 Found", location, "");
    let result = upload(&url, quick());
    assert_eq!(result, Err(PortalError::Offline { reason: "the portal answered HTTP 302".into(), slow: false }));
    assert_eq!((requests.lock().unwrap().len(), elsewhere_requests.lock().unwrap().len()), (1, 0));
}

#[test]
fn an_answer_over_the_size_cap_is_cut_off() {
    let (url, _) = answering("200 OK", "", vec![b' '; 8 * 1024 * 1024 + 1]);
    let timeouts = Timeouts { body: Duration::from_secs(20), overall: Duration::from_secs(20), ..quick() };
    let result = upload(&url, timeouts);
    assert!(matches!(result, Err(PortalError::Offline { slow: true, .. })), "{result:?}");
}

// ---- answers that are ----

/// A gzip file of one stored (not compressed) block.
fn gzip(data: &[u8]) -> Vec<u8> {
    let length = u16::try_from(data.len()).unwrap();
    let mut crc = !0u32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    let mut file = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff, 1];
    file.extend(length.to_le_bytes());
    file.extend((!length).to_le_bytes());
    file.extend(data);
    file.extend((!crc).to_le_bytes());
    file.extend(u32::from(length).to_le_bytes());
    file
}

#[test]
fn an_upload_is_sent_as_the_protocol_says_and_a_gzip_answer_is_unpacked() {
    let expected: PushResponse = serde_json::from_str(&fixture("push.response.json")).unwrap();
    let (url, requests) = answering("200 OK", "Content-Encoding: gzip\r\n", gzip(fixture("push.response.json").as_bytes()));
    let request: PushRequest = serde_json::from_str(&fixture("push.request.json")).unwrap();
    // A trailing slash on the address is no reason for `//api`.
    let result = HttpPortal::new(quick()).upload(&format!("{url}/"), "ord_test", &request);
    assert_eq!(result, Ok(expected));

    let requests = requests.lock().unwrap();
    let (head, body) = requests[0].split_once("\r\n\r\n").unwrap();
    let head = head.to_ascii_lowercase();
    assert!(head.starts_with("post /api/sync/v1/events http/1.1\r\n"), "{head}");
    for header in ["authorization: bearer ord_test", "accept-encoding: gzip", "content-type: application/json"] {
        assert!(head.lines().any(|line| line.starts_with(header)), "{header} in {head}");
    }
    assert_eq!(serde_json::from_str::<PushRequest>(body).unwrap(), request);
}

#[test]
fn a_page_is_asked_for_as_the_protocol_says() {
    let expected: ChangesResponse = serde_json::from_str(&fixture("changes.directory.json")).unwrap();
    let (url, requests) = answering("200 OK", "", fixture("changes.directory.json"));
    assert_eq!(HttpPortal::new(quick()).pull(&url, "ord_test", Lane::Directory, 88_189, 1000), Ok(expected));
    let requests = requests.lock().unwrap();
    let request = &requests[0];
    assert!(request.starts_with("GET /api/sync/v1/changes?lane=directory&since=88189&limit=1000 HTTP/1.1\r\n"), "{request}");
    assert!(request.to_ascii_lowercase().contains("authorization: bearer ord_test\r\n"));
}

#[test]
fn pairing_sends_no_token() {
    let (url, requests) = answering("200 OK", "", fixture("pair.response.json"));
    let request: PairRequest = serde_json::from_str(&fixture("pair.request.json")).unwrap();
    let response = HttpPortal::new(quick()).pair(&url, &request).unwrap();
    assert_eq!(response.device_name, "Tahvel 1");
    let requests = requests.lock().unwrap();
    assert!(requests[0].starts_with("POST /api/sync/v1/pair HTTP/1.1\r\n"));
    assert!(!requests[0].to_ascii_lowercase().contains("authorization"));
}

#[test]
fn each_error_of_the_protocol_maps_to_its_reaction() {
    let error = |code: &str| format!(r#"{{"error": {{"code": "{code}", "message": "From the portal"}}}}"#);
    let message = || "From the portal".to_owned();
    let offline = |reason: &str| PortalError::Offline { reason: reason.into(), slow: false };
    let cases: Vec<(&'static str, &'static str, String, PortalError)> = vec![
        ("400 Bad Request", "", error("bad_request"), PortalError::BadRequest(message())),
        ("400 Bad Request", "", error("pairing_invalid"), PortalError::PairingInvalid),
        ("401 Unauthorized", "", error("unauthorized"), PortalError::Unauthorized(message())),
        ("409 Conflict", "", error("stream_forked"), PortalError::StreamForked),
        ("413 Content Too Large", "", error("batch_too_large"), PortalError::BatchTooLarge),
        ("426 Upgrade Required", "", error("upgrade_required"), PortalError::UpgradeRequired(message())),
        ("429 Too Many Requests", "Retry-After: 7\r\n", error("rate_limited"), PortalError::RateLimited(Some(7))),
        ("429 Too Many Requests", "", error("rate_limited"), PortalError::RateLimited(None)),
        ("500 Internal Server Error", "", error("internal"), offline("the portal answered HTTP 500: From the portal")),
        ("502 Bad Gateway", "", "<html>nginx</html>".into(), offline("the portal answered HTTP 502")),
        // A refusal this app does not know is a bug to show, not a reason to act.
        ("404 Not Found", "", error("not_found"), PortalError::BadRequest(message())),
        ("409 Conflict", "", error("something_new"), PortalError::BadRequest(message())),
        // Something on the way that answers in the portal's place.
        ("401 Unauthorized", "", "<html>Proxy login</html>".into(), offline("the portal answered HTTP 401")),
        ("413 Content Too Large", "", "<html>nginx</html>".into(), offline("the portal answered HTTP 413")),
    ];
    for (status, headers, body, expected) in cases {
        let (url, _) = answering(status, headers, body);
        assert_eq!(upload(&url, quick()), Err(expected), "{status}");
    }
}

#[test]
fn a_rejected_token_over_http_blocks_the_engine() {
    let (url, requests) = answering("401 Unauthorized", "", fixture("error.json"));
    let mut rig = Rig::open(tempfile::tempdir().unwrap(), HttpPortal::new(quick()), Arc::new(AtomicU64::new(0)));
    rig.pair_by_hand(&url, "ord_revoked");
    rig.save(saved("1", 500));
    assert!(matches!(rig.step(), Step::Upload { .. }));
    assert_eq!(rig.step(), Step::Wait(None));
    let status = rig.status();
    assert_eq!((status.blocker, status.pending), (Some(crate::Blocker::NeedsPairing), 1));
    assert_eq!(status.last_error.as_deref(), Some("Unknown or revoked device token"));
    assert_eq!(requests.lock().unwrap().len(), 1);
}

#[test]
fn https_goes_through_the_system_s_tls() {
    // The other side answers the TLS greeting in plain text.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let _ = stream.read(&mut [0; 512]);
            let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n");
        }
    });
    let result = upload(&format!("https://{address}"), quick());
    // The handshake was tried, by the system's TLS, and its failure is an ordinary "offline".
    let Err(PortalError::Offline { reason, .. }) = result else { panic!("{result:?}") };
    assert!(reason.starts_with("native-tls:"), "{reason}");
}

// ---- everything together ----

fn reply<T: serde::Serialize>(result: Result<T, PortalError>) -> Vec<u8> {
    let (status, code, message) = match result {
        Ok(answer) => return response("200 OK", "Content-Type: application/json\r\n", &serde_json::to_vec(&answer).unwrap()),
        Err(PortalError::PairingInvalid) => ("400 Bad Request", "pairing_invalid", String::new()),
        Err(PortalError::Unauthorized(message)) => ("401 Unauthorized", "unauthorized", message),
        Err(PortalError::StreamForked) => ("409 Conflict", "stream_forked", String::new()),
        Err(other) => ("500 Internal Server Error", "internal", other.reason()),
    };
    response(status, "", json!({ "error": { "code": code, "message": message } }).to_string().as_bytes())
}

/// The fake portal behind the three endpoints of protocol.md.
fn serve_fake(portal: FakePortal) -> String {
    let (url, _) = serve(move |request, stream| {
        let (head, body) = request.split_once("\r\n\r\n").unwrap();
        let target = head.split(' ').nth(1).unwrap();
        let mut headers = head.lines().filter_map(|line| line.split_once(": "));
        let authorization = headers.find(|(name, _)| name.eq_ignore_ascii_case("authorization"));
        let token = authorization.and_then(|(_, value)| value.strip_prefix("Bearer ")).unwrap_or_default();
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let query: HashMap<&str, &str> = query.split('&').filter_map(|pair| pair.split_once('=')).collect();
        let answer = match path {
            "/api/sync/v1/pair" => reply(portal.pair("", &serde_json::from_str(body).unwrap())),
            "/api/sync/v1/events" => reply(portal.upload("", token, &serde_json::from_str(body).unwrap())),
            "/api/sync/v1/changes" => {
                let lane = Lane::ALL.into_iter().find(|lane| lane.as_str() == query["lane"]).unwrap();
                reply(portal.pull("", token, lane, query["since"].parse().unwrap(), query["limit"].parse().unwrap()))
            }
            other => panic!("no such endpoint: {other}"),
        };
        drop(stream.write_all(&answer));
    });
    url
}

/// What `tests/portal_e2e.rs` does against a real portal, here against the fake
/// one: the public API, the real thread, the real HTTP client.
#[test]
fn pair_upload_and_download_over_http() {
    let portal = FakePortal::new();
    portal.with(|server| {
        server.codes.insert("K7QM2XPD".into(), "Tahvel 1".into());
        for n in 0..1_500 {
            server.data.put(person(&n.to_string()));
        }
    });
    let url = serve_fake(portal.clone());
    let dir = tempfile::tempdir().unwrap();
    let (to_test, store_events) = mpsc::channel();
    let (store, _store_thread) = or_store::spawn(dir.path().into(), move |event| drop(to_test.send(event)));
    store.append(1, 0, vec![saved("7", 650)]);
    let (to_test, events) = mpsc::channel();
    let sync = crate::spawn(dir.path().into(), store.clone(), move |event| drop(to_test.send(event)));
    sync.pair(url, "k7qm-2xpd".into());

    let mut paired = None;
    loop {
        match events.recv_timeout(Duration::from_secs(30)).expect("sync settles in time") {
            SyncEvent::Paired(result) => paired = Some(result),
            SyncEvent::Status(status) if paired.is_some() && status.link == Link::Online && status.pending == 0 => break,
            SyncEvent::Status(_) => {}
        }
    }
    assert_eq!(paired, Some(Ok(Paired { device_name: "Tahvel 1".into() })));

    store.flush();
    let state = SyncReader::open(dir.path()).unwrap().state().unwrap();
    assert_eq!((state.acked_seq, state.head_seq), (1, 1));
    portal.with(|server| {
        assert_eq!(state.cursors, Lane::ALL.map(|lane| server.data.head(lane)));
        assert_eq!(server.data.applied.len(), 1);
    });
    let downloaded: Vec<Row> = store_events
        .try_iter()
        .filter_map(|event| if let StoreEvent::Changes(changes) = event { Some(changes) } else { None })
        .flatten()
        .filter_map(|change| if let Change::Put(row) = change { Some(row) } else { None })
        .collect();
    assert_eq!(downloaded.iter().filter(|row| matches!(row, Row::Competitor(_))).count(), 1_500);
    let echo = |row: &Row| matches!(row, Row::Registration(echo) if echo.competitor_id == "7" && echo.paid_cents == 650);
    assert!(downloaded.iter().any(echo));
}
