//! Posts messages to PostHog, and reads which of them arrived.

use std::io::Read;
use std::time::Duration;

use reqwest::blocking::Client;
use serde_json::{json, Value};
use uuid::Uuid;

/// PostHog's servers in the EU.
const HOST: &str = "https://eu.i.posthog.com";
/// Names VNCove's project there. It is public by design: it can add messages, and never read or
/// delete any. Empty means that no build sends anything.
const PROJECT: &str = "phc_poEA7uUMDjaCyeDfY2MzdXmWXj6fWAaekyVhNzZq5uCt";

const LONGEST_REPLY: u64 = 256 * 1024;

pub struct Target {
    url: String,
    project: String,
    /// Before the first message of a run, so that starting VNCove comes first.
    pub pause: Duration,
}

impl Target {
    /// Where this build sends to. A build someone makes on their own sends nowhere.
    pub fn of_this_build() -> Option<Self> {
        if let Some(mock) = mock() {
            return Some(Self::at(&mock, "phc_mock", Duration::ZERO));
        }
        let official = super::LIVE || super::TEST;
        (official && !PROJECT.is_empty()).then(|| Self::at(HOST, PROJECT, Duration::from_secs(5)))
    }

    pub fn at(host: &str, project: &str, pause: Duration) -> Self {
        Self { url: format!("{host}/i/v1/analytics/events"), project: project.into(), pause }
    }
}

/// A stand-in for PostHog on this computer, for tests. A released build ignores it.
pub fn mock() -> Option<String> {
    let mock = std::env::var("VNCOVE_TELEMETRY_MOCK").ok().filter(|_| !super::LIVE)?;
    mock.strip_prefix("http://127.0.0.1:")?.parse::<u16>().ok()?;
    Some(mock)
}

#[derive(Debug, Default, PartialEq)]
pub struct Reply {
    pub arrived: Vec<String>,
    /// PostHog will never take these.
    pub refused: Vec<String>,
    /// Some have to be sent again, and not before this.
    pub again: Option<Duration>,
}

pub struct Sender {
    target: Target,
    client: Option<Client>,
    /// The same batch keeps its number when it is sent again.
    last: Option<(Vec<String>, Uuid, u32)>,
}

impl Sender {
    pub fn new(target: Target) -> Self {
        Self { target, client: None, last: None }
    }

    pub fn send(&mut self, batch: &[Value]) -> Reply {
        let ids: Vec<String> = batch.iter().filter_map(|m| m["uuid"].as_str()).map(Into::into).collect();
        let (request, attempt) = match self.last.take() {
            Some((same, request, attempt)) if same == ids => (request, attempt + 1),
            _ => (Uuid::new_v4(), 1),
        };
        let reply = match self.post(batch, request, attempt) {
            Some((status, after, body)) => read_reply(status, after, &body, &ids),
            None => Reply { again: Some(Duration::ZERO), ..Reply::default() },
        };
        self.last = Some((ids, request, attempt));
        reply
    }

    /// Status, how long to wait, and the answer. `None` without a connection.
    fn post(&mut self, batch: &[Value], request: Uuid, attempt: u32) -> Option<(u16, Duration, Value)> {
        let client = match &self.client {
            Some(client) => client,
            None => self.client.insert(client(&self.target.url).ok()?),
        };
        let now = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S.000Z").to_string();
        let version = env!("CARGO_PKG_VERSION");
        let answer = client
            .post(&self.target.url)
            .bearer_auth(&self.target.project)
            .header("PostHog-Sdk-Info", format!("vncove/{version}"))
            .header("PostHog-Request-Id", request.to_string())
            .header("PostHog-Attempt", attempt.to_string())
            .header("PostHog-Request-Timestamp", &now)
            .json(&json!({ "created_at": now, "batch": batch }))
            .send()
            .ok()?;
        let status = answer.status().as_u16();
        let after = answer.headers().get("retry-after").and_then(|v| v.to_str().ok()?.parse().ok()).unwrap_or(0);
        let after = Duration::from_secs(after).min(super::LONGEST_WAIT);
        let mut body = Vec::new();
        answer.take(LONGEST_REPLY).read_to_end(&mut body).ok()?;
        Some((status, after, serde_json::from_slice(&body).unwrap_or_default()))
    }
}

fn client(url: &str) -> reqwest::Result<Client> {
    Client::builder()
        .https_only(url.starts_with("https:"))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(concat!("VNCove/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(20))
        .build()
}

fn read_reply(status: u16, after: Duration, body: &Value, ids: &[String]) -> Reply {
    let mut reply = Reply::default();
    let results = body["results"].as_object();
    match (status, results) {
        (200..=299, Some(results)) => {
            for id in ids {
                let result = results.get(id).and_then(|r| r["result"].as_str());
                match result {
                    Some("retry") | None => reply.again = Some(after),
                    Some("drop") => reply.refused.push(id.clone()),
                    // PostHog asks to treat a result it adds later as stored.
                    Some(_) => reply.arrived.push(id.clone()),
                }
            }
        }
        // Not PostHog's answer, such as the sign-in page of a public network.
        (200..=399, _) | (404 | 408 | 429 | 500.., _) => reply.again = Some(after),
        _ => reply.refused = ids.to_vec(),
    }
    reply
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    /// What arrived at the stand-in for PostHog.
    #[derive(Clone, Default)]
    pub struct Mock {
        pub host: String,
        pub requests: Arc<Mutex<Vec<(String, Value)>>>,
        /// Answers for the next requests: status and result of every event. Then all are `ok`.
        pub answers: Arc<Mutex<Vec<(u16, &'static str)>>>,
        /// How long every answer asks to wait, if it does.
        pub retry_after: Arc<Mutex<Option<&'static str>>>,
    }

    impl Mock {
        pub fn start() -> Self {
            use std::io::{BufRead, BufReader, Write};
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let mock = Self { host: format!("http://{}", listener.local_addr().unwrap()), ..Self::default() };
            let this = mock.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let mut stream = BufReader::new(stream.unwrap());
                    let mut head = String::new();
                    while !head.ends_with("\r\n\r\n") {
                        if stream.read_line(&mut head).unwrap_or(0) == 0 {
                            break;
                        }
                    }
                    let length = head.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length: ")?.parse().ok());
                    let mut body = vec![0; length.unwrap_or(0)];
                    stream.read_exact(&mut body).unwrap();
                    // A followed redirect or a plain look has no body.
                    let body: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({ "batch": [] }));
                    let mut answers = this.answers.lock().unwrap();
                    let (status, result) = if answers.is_empty() { (200, "ok") } else { answers.remove(0) };
                    let ids = body["batch"].as_array().unwrap().iter().map(|m| m["uuid"].as_str().unwrap().to_string());
                    let results: serde_json::Map<_, _> = ids.map(|id| (id, json!({ "result": result }))).collect();
                    let text = if result.is_empty() { "<html>".into() } else { json!({ "results": results }).to_string() };
                    this.requests.lock().unwrap().push((head, body));
                    let after = this.retry_after.lock().unwrap().map(|v| format!("Retry-After: {v}\r\n")).unwrap_or_default();
                    let _ = write!(stream.get_mut(), "HTTP/1.1 {status} X\r\nLocation: {}/elsewhere\r\n{after}Connection: close\r\nContent-Length: {}\r\n\r\n{text}", this.host, text.len());
                }
            });
            mock
        }

        pub fn target(&self) -> Target {
            Target::at(&self.host, "phc_mock", Duration::ZERO)
        }

        pub fn seen(&self) -> Vec<Value> {
            let requests = self.requests.lock().unwrap();
            requests.iter().flat_map(|(_, body)| body["batch"].as_array().unwrap().clone()).collect()
        }
    }

    fn batch(ids: &[&str]) -> Vec<Value> {
        ids.iter().map(|id| json!({ "uuid": id })).collect()
    }

    #[test]
    fn each_answer_decides_what_happens_to_a_message() {
        let mock = Mock::start();
        let ids = vec!["a".to_string(), "b".to_string()];
        let again = |again| Reply { again, ..Reply::default() };
        for (answer, expected) in [
            ((200, "ok"), Reply { arrived: ids.clone(), ..Reply::default() }),
            ((200, "warning"), Reply { arrived: ids.clone(), ..Reply::default() }),
            ((200, "drop"), Reply { refused: ids.clone(), ..Reply::default() }),
            ((200, "retry"), again(Some(Duration::ZERO))),
            ((200, ""), again(Some(Duration::ZERO))),
            ((302, ""), again(Some(Duration::ZERO))),
            ((307, ""), again(Some(Duration::ZERO))),
            ((404, ""), again(Some(Duration::ZERO))),
            ((429, ""), again(Some(Duration::ZERO))),
            ((503, ""), again(Some(Duration::ZERO))),
            ((400, ""), Reply { refused: ids.clone(), ..Reply::default() }),
            ((402, ""), Reply { refused: ids.clone(), ..Reply::default() }),
        ] {
            mock.answers.lock().unwrap().push(answer);
            assert_eq!(Sender::new(mock.target()).send(&batch(&["a", "b"])), expected, "{answer:?}");
        }
        assert_eq!(mock.requests.lock().unwrap().len(), 12, "a redirect was followed");
    }

    #[test]
    fn a_server_cant_make_messages_wait_for_longer_than_half_an_hour() {
        let mock = Mock::start();
        for (asked, waits) in [("120", 120), ("1800", 1800), ("1801", 1800), ("18446744073709551615", 1800), ("soon", 0)] {
            *mock.retry_after.lock().unwrap() = Some(asked);
            mock.answers.lock().unwrap().push((429, ""));
            let reply = Sender::new(mock.target()).send(&batch(&["a"]));
            assert_eq!(reply.again, Some(Duration::from_secs(waits)), "{asked}");
        }
    }

    #[test]
    fn without_a_connection_messages_wait() {
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let mut sender = Sender::new(Target::at(&format!("http://127.0.0.1:{port}"), "phc_mock", Duration::ZERO));
        assert_eq!(sender.send(&batch(&["a"])), Reply { again: Some(Duration::ZERO), ..Reply::default() });
    }

    #[test]
    fn a_request_says_only_what_posthog_requires() {
        let mock = Mock::start();
        mock.answers.lock().unwrap().push((503, ""));
        let mut sender = Sender::new(mock.target());
        sender.send(&batch(&["a"]));
        sender.send(&batch(&["a"]));
        sender.send(&batch(&["b"]));
        let requests = mock.requests.lock().unwrap();
        let header = |at: usize, name: &str| {
            let line = requests[at].0.lines().find_map(|l| l.to_lowercase().strip_prefix(&format!("{name}: ")).map(String::from));
            line.unwrap_or_default()
        };
        let names: Vec<_> = requests[0].0.lines().skip(1).filter_map(|l| Some(l.split_once(": ")?.0.to_lowercase())).collect();
        for name in &names {
            let known = ["host", "authorization", "content-type", "content-length", "user-agent", "accept"];
            assert!(known.contains(&name.as_str()) || name.starts_with("posthog-"), "{name}");
        }
        assert!(requests[0].0.starts_with("POST /i/v1/analytics/events HTTP/1.1\r\n"));
        assert_eq!(header(0, "authorization"), "bearer phc_mock");
        assert_eq!(header(0, "user-agent"), concat!("vncove/", env!("CARGO_PKG_VERSION")));
        assert_eq!(requests[0].1.as_object().unwrap().len(), 2);
        assert_eq!([0, 1, 2].map(|at| header(at, "posthog-attempt")), ["1", "2", "1"]);
        assert_eq!(header(0, "posthog-request-id"), header(1, "posthog-request-id"));
        assert_ne!(header(1, "posthog-request-id"), header(2, "posthog-request-id"));
    }

    #[test]
    fn posthog_is_reached_over_https_only() {
        assert!(HOST.starts_with("https://eu."));
        let mock = Mock::start();
        assert!(client(&mock.host).unwrap().get(&mock.host).send().unwrap().status().is_success());
        assert!(client(HOST).unwrap().get(&mock.host).send().is_err());
        assert_eq!(mock.requests.lock().unwrap().len(), 1);
    }

    /// `cargo test` must never reach the real project.
    #[test]
    fn a_test_run_has_no_target() {
        assert!(Target::of_this_build().is_none());
    }
}
