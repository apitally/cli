use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use ureq::http::Response;
use ureq::{Body, BodyReader};

#[derive(Debug)]
pub enum CliError {
    Auth(String),
    Input(String),
    Api(String),
}

impl std::fmt::Display for CliError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Auth(msg) | Self::Input(msg) | Self::Api(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for CliError {}

pub fn auth_err(msg: impl Into<String>) -> anyhow::Error {
    CliError::Auth(msg.into()).into()
}

pub fn input_err(msg: impl Into<String>) -> anyhow::Error {
    CliError::Input(msg.into()).into()
}

pub fn api_err(msg: impl Into<String>) -> anyhow::Error {
    CliError::Api(msg.into()).into()
}

pub fn ansi(code: &str, text: impl std::fmt::Display) -> String {
    if std::io::stderr().is_terminal() {
        format!("\x1b[{code}m{text}\x1b[0m")
    } else {
        text.to_string()
    }
}

pub fn default_db_path() -> Result<PathBuf> {
    let home = dirs::home_dir().context("could not determine home directory")?;
    Ok(home.join(".apitally").join("data.duckdb"))
}

pub fn resolve_db(db: Option<Option<PathBuf>>) -> Result<Option<PathBuf>> {
    match db {
        None => Ok(None),
        Some(Some(p)) => Ok(Some(p)),
        Some(None) => default_db_path().map(Some),
    }
}

pub fn open_db(path: &Path) -> Result<duckdb::Connection> {
    duckdb::Connection::open(path)
        .with_context(|| format!("failed to open database {}", path.display()))
}

/// If `s` is a compact duration string (`<digits><m|h|d|w>`, e.g. `24h` or `7d`) or a simple
/// ISO 8601 duration with a single month, week, day, hour or minute component (`P1M`, `P14D`,
/// `-P2W`, `PT24H`, `PT30M`), returns the UTC instant that far in the past as RFC 3339. A month
/// counts as 30 days. Otherwise returns `s` unchanged.
pub fn resolve_relative_datetime(s: &str) -> String {
    let unsigned = s.strip_prefix('-').unwrap_or(s);
    // Compact units are lowercase only, so that 3M (often meant as months) is not read as 3 minutes
    let normalized = if unsigned.starts_with(['p', 'P']) {
        unsigned.to_ascii_lowercase()
    } else {
        unsigned.to_owned()
    };
    let (designator, amount) = if let Some(amount) = normalized.strip_prefix("pt") {
        ("pt", amount)
    } else if let Some(amount) = normalized.strip_prefix('p') {
        ("p", amount)
    } else {
        ("", normalized.as_str())
    };
    let Some(unit) = amount.bytes().last() else {
        return s.to_owned();
    };
    let seconds_per_unit = match (designator, unit) {
        ("" | "pt", b'm') => 60,
        ("" | "pt", b'h') => 3600,
        ("" | "p", b'd') => 86_400,
        ("" | "p", b'w') => 604_800,
        ("p", b'm') => 30 * 86_400,
        _ => return s.to_owned(),
    };
    let prefix = &amount[..amount.len() - 1];
    if prefix.is_empty() || !prefix.bytes().all(|c| c.is_ascii_digit()) {
        return s.to_owned();
    }
    let Ok(n) = prefix.parse::<i64>() else {
        return s.to_owned();
    };
    let Some(secs) = n.checked_mul(seconds_per_unit) else {
        return s.to_owned();
    };
    let duration = chrono::Duration::seconds(secs);
    let Some(dt) = chrono::Utc::now().checked_sub_signed(duration) else {
        return s.to_owned();
    };
    dt.to_rfc3339()
}

/// Parses a string as either a JSON array or a comma-separated list of strings.
pub fn parse_string_list(s: &str) -> Result<serde_json::Value> {
    let s = s.trim_start();
    if s.starts_with('[') {
        return serde_json::from_str::<serde_json::Value>(s).map_err(Into::into);
    }
    let items: Vec<&str> = s
        .split(',')
        .map(|item| item.trim())
        .filter(|item| !item.is_empty())
        .collect();
    Ok(serde_json::json!(items))
}

const MAX_RETRY_WAIT: Duration = Duration::from_secs(60);
const MAX_RETRIES: u32 = 2;

pub fn api_get(url: &str, api_key: &str, query: &[(&str, &str)]) -> Result<Response<Body>> {
    send_with_retry(|| {
        let mut req = ureq::get(url)
            .header("Api-Key", api_key)
            .config()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(5)))
            .timeout_recv_response(Some(Duration::from_secs(15)))
            .build();
        for (key, value) in query {
            req = req.query(key, value);
        }
        req.call().map_err(|e| api_err(e.to_string()))
    })
}

pub fn api_post(url: &str, api_key: &str, body: &serde_json::Value) -> Result<Response<Body>> {
    send_with_retry(|| {
        ureq::post(url)
            .header("Api-Key", api_key)
            .config()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(5)))
            .timeout_recv_response(Some(Duration::from_secs(15)))
            .build()
            .send_json(body)
            .map_err(|e| api_err(e.to_string()))
    })
}

pub fn api_post_without_key(url: &str, body: &serde_json::Value) -> Result<Response<Body>> {
    send_with_retry(|| {
        ureq::post(url)
            .config()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(5)))
            .timeout_recv_response(Some(Duration::from_secs(15)))
            .build()
            .send_json(body)
            .map_err(|e| api_err(e.to_string()))
    })
}

/// Arrow's `StreamReader` treats an `UnexpectedEof` error as the end of the stream, so an
/// interrupted response is reported with a different error kind.
pub struct ArrowBodyReader(pub BodyReader<'static>);

impl io::Read for ArrowBodyReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf).map_err(|e| match e.kind() {
            io::ErrorKind::UnexpectedEof => io::Error::new(io::ErrorKind::ConnectionAborted, e),
            _ => e,
        })
    }
}

fn retry_after_delay(response: &Response<Body>) -> Duration {
    let secs = response
        .headers()
        .get("Retry-After")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(1);
    Duration::from_secs(secs)
}

fn send_with_retry(mut send: impl FnMut() -> Result<Response<Body>>) -> Result<Response<Body>> {
    let mut waited = Duration::ZERO;
    let mut retries = 0;
    loop {
        let mut response = send()?;
        if response.status().as_u16() == 429 {
            let delay = retry_after_delay(&response);
            if retries < MAX_RETRIES && waited + delay <= MAX_RETRY_WAIT {
                eprintln!("Rate limited, retrying in {}s...", delay.as_secs());
                std::thread::sleep(delay);
                waited += delay;
                retries += 1;
                continue;
            }
        }
        check_response(&mut response)?;
        return Ok(response);
    }
}

fn check_response(response: &mut Response<Body>) -> Result<()> {
    let status = response.status().as_u16();
    if status >= 400 {
        let body = response.body_mut().read_to_string().unwrap_or_default();
        let msg = format!("API returned {status} status:\n{body}");
        return Err(match status {
            401 | 403 => auth_err(msg),
            400 | 404 | 422 => input_err(msg),
            _ => api_err(msg),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use super::*;

    fn resp(status: u16) -> Response<Body> {
        Response::builder()
            .status(status)
            .body(Body::builder().data(""))
            .unwrap()
    }

    #[test]
    fn test_resolve_db() {
        assert!(resolve_db(None).unwrap().is_none());

        let p = PathBuf::from("/tmp/my.db");
        assert_eq!(resolve_db(Some(Some(p.clone()))).unwrap().unwrap(), p);

        let resolved = resolve_db(Some(None)).unwrap().unwrap();
        assert!(resolved.ends_with("data.duckdb"));
        assert!(resolved.to_string_lossy().contains(".apitally"));
    }

    #[test]
    fn test_resolve_relative_datetime() {
        assert_eq!(
            resolve_relative_datetime("2025-01-01T00:00:00Z"),
            "2025-01-01T00:00:00Z"
        );

        fn assert_approximately_now_minus(out: &str, expected_secs: i64) {
            let t: chrono::DateTime<chrono::Utc> = out.parse().expect("parse rfc3339");
            let ago = (chrono::Utc::now() - t).num_seconds();
            assert!(
                (ago - expected_secs).abs() <= 3,
                "expected ~{expected_secs}s ago, got {ago}s ({out:?})"
            );
        }

        assert_approximately_now_minus(&resolve_relative_datetime("30m"), 30 * 60);
        assert_approximately_now_minus(&resolve_relative_datetime("2h"), 2 * 3600);
        assert_approximately_now_minus(&resolve_relative_datetime("3d"), 259_200);
        assert_approximately_now_minus(&resolve_relative_datetime("1w"), 604_800);

        assert_approximately_now_minus(&resolve_relative_datetime("P14D"), 14 * 86_400);
        assert_approximately_now_minus(&resolve_relative_datetime("-P14D"), 14 * 86_400);
        assert_approximately_now_minus(&resolve_relative_datetime("p14d"), 14 * 86_400);
        assert_approximately_now_minus(&resolve_relative_datetime("-2h"), 2 * 3600);
        assert_approximately_now_minus(&resolve_relative_datetime("PT24H"), 24 * 3600);
        assert_approximately_now_minus(&resolve_relative_datetime("PT30M"), 30 * 60);
        assert_approximately_now_minus(&resolve_relative_datetime("-PT30M"), 30 * 60);

        assert_approximately_now_minus(&resolve_relative_datetime("P1M"), 30 * 86_400);
        assert_approximately_now_minus(&resolve_relative_datetime("-P3M"), 90 * 86_400);

        for unsupported in ["P1H", "PT1D", "TP1M", "T5M", "PP5M", "3M", "7D"] {
            assert_eq!(resolve_relative_datetime(unsupported), unsupported);
        }
    }

    #[test]
    fn test_parse_string_list() {
        assert_eq!(
            parse_string_list(r#"["requests","error_rate"]"#).unwrap(),
            serde_json::json!(["requests", "error_rate"])
        );
        assert_eq!(
            parse_string_list("requests,error_rate").unwrap(),
            serde_json::json!(["requests", "error_rate"])
        );
        assert_eq!(
            parse_string_list("requests").unwrap(),
            serde_json::json!(["requests"])
        );
        assert_eq!(
            parse_string_list("requests , error_rate").unwrap(),
            serde_json::json!(["requests", "error_rate"])
        );
        assert_eq!(
            parse_string_list("requests,,error_rate").unwrap(),
            serde_json::json!(["requests", "error_rate"])
        );
        assert!(parse_string_list("[foo]").is_err());
    }

    #[test]
    fn test_check_response() {
        assert!(check_response(&mut resp(200)).is_ok());

        for (status, expect_variant) in [
            (401u16, "Auth"),
            (403, "Auth"),
            (400, "Input"),
            (404, "Input"),
            (422, "Input"),
            (500, "Api"),
        ] {
            let err = check_response(&mut resp(status)).unwrap_err();
            let variant = match err.downcast_ref::<CliError>().unwrap() {
                CliError::Auth(_) => "Auth",
                CliError::Input(_) => "Input",
                CliError::Api(_) => "Api",
            };
            assert_eq!(variant, expect_variant, "status {status}");
        }
    }

    #[test]
    fn test_arrow_body_reader_interrupted_response() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0; 1024]).unwrap();
            let head = b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n";
            stream.write_all(head).unwrap();
        });
        let response = api_get(&url, "test-key", &[]).unwrap();
        let reader = ArrowBodyReader(response.into_body().into_reader());
        let err = io::read_to_string(reader).unwrap_err();
        assert_ne!(err.kind(), io::ErrorKind::UnexpectedEof);
    }
}

#[cfg(test)]
pub(crate) mod test_utils {
    use std::path::PathBuf;

    pub fn temp_db() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("test.db");
        (dir, db_path)
    }

    pub fn parse_ndjson(buf: &[u8]) -> Vec<serde_json::Value> {
        std::str::from_utf8(buf)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }
}
