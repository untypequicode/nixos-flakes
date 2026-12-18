//! Client HTTP minimal (synchrone, sans dépendance) de l'API du démon, pour la CLI : lit
//! `dashboard.json`, s'authentifie par `Authorization: Bearer`, suit un job par sondage de
//! `GET /api/jobs/{id}?since=N`.

use crate::failure::Failure;
use nixos_flakes_core::dashboard::{self, DashboardFile};
use nixos_flakes_core::jobs::{JobSnapshot, JobState};
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const IO_TIMEOUT: Duration = Duration::from_secs(60);
/// Période de sondage d'un job suivi.
const POLL: Duration = Duration::from_millis(300);

/// Erreur d'un appel à l'API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientError {
    /// Code HTTP (`None` : pas de réponse).
    pub status: Option<u16>,
    pub error: String,
    pub piste: Option<String>,
}

impl ClientError {
    fn io(e: impl std::fmt::Display) -> Self {
        ClientError {
            status: None,
            error: format!("démon injoignable : {e}"),
            piste: None,
        }
    }
}

impl From<ClientError> for Failure {
    fn from(e: ClientError) -> Self {
        let mut f = Failure::new(e.error);
        if e.status == Some(409) {
            f = f.with_code(crate::failure::EXIT_BUSY);
        }
        match e.piste {
            Some(p) => f.with_hint(p),
            None => f,
        }
    }
}

/// Client de l'API du démon.
#[derive(Debug, Clone)]
pub struct Client {
    base: String,
    addr: SocketAddr,
    host: String,
    token: String,
}

/// Réponse brute.
struct Raw {
    status: u16,
    body: Vec<u8>,
}

impl Client {
    /// Client d'après `dashboard.json` (sans vérifier que le démon répond).
    pub fn from_file(info: &DashboardFile) -> Option<Client> {
        let host = info.url.strip_prefix("http://")?.trim_end_matches('/');
        let addr: SocketAddr = host.parse().ok()?;
        if !addr.ip().is_loopback() {
            return None;
        }
        Some(Client {
            base: format!("http://{host}"),
            addr,
            host: host.to_string(),
            token: info.token.clone(),
        })
    }

    /// Client du démon de la session s'il répond (`GET /api/status`), sinon `None`.
    pub fn connect() -> Option<Client> {
        let path = dashboard::file_path()?;
        let info = dashboard::read_file(&path)?;
        if !dashboard::pid_alive(info.pid) {
            return None;
        }
        let c = Client::from_file(&info)?;
        c.get_json("/api/status").ok().map(|_| c)
    }

    /// `http://127.0.0.1:<port>`.
    pub fn base_url(&self) -> &str {
        &self.base
    }

    fn request(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Raw, ClientError> {
        let mut s =
            TcpStream::connect_timeout(&self.addr, CONNECT_TIMEOUT).map_err(ClientError::io)?;
        s.set_read_timeout(Some(IO_TIMEOUT))
            .map_err(ClientError::io)?;
        s.set_write_timeout(Some(IO_TIMEOUT))
            .map_err(ClientError::io)?;
        let payload = body.map(Value::to_string).unwrap_or_default();
        let mut req = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\nAccept: application/json\r\nConnection: close\r\n",
            self.host, self.token
        );
        if body.is_some() || method != "GET" {
            req.push_str(&format!(
                "Content-Type: application/json\r\nContent-Length: {}\r\n",
                payload.len()
            ));
        }
        req.push_str("\r\n");
        req.push_str(&payload);
        s.write_all(req.as_bytes()).map_err(ClientError::io)?;
        let mut buf = Vec::new();
        s.read_to_end(&mut buf).map_err(ClientError::io)?;
        parse_response(&buf).ok_or_else(|| ClientError::io("réponse HTTP illisible"))
    }

    fn json(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, ClientError> {
        let raw = self.request(method, path, body)?;
        let v: Value = serde_json::from_slice(&raw.body).unwrap_or(Value::Null);
        if (200..300).contains(&raw.status) {
            return Ok(v);
        }
        Err(ClientError {
            status: Some(raw.status),
            error: v.get("error").and_then(Value::as_str).map_or_else(
                || format!("le démon a répondu {}", raw.status),
                str::to_string,
            ),
            piste: v.get("piste").and_then(Value::as_str).map(str::to_string),
        })
    }

    pub fn get_json(&self, path: &str) -> Result<Value, ClientError> {
        self.json("GET", path, None)
    }

    pub fn post_json(&self, path: &str, body: &Value) -> Result<Value, ClientError> {
        self.json("POST", path, Some(body))
    }

    /// Crée un job (`POST /api/jobs`).
    pub fn create_job(&self, spec: &Value) -> Result<JobSnapshot, ClientError> {
        let v = self.post_json("/api/jobs", spec)?;
        serde_json::from_value(v.get("job").cloned().unwrap_or_default())
            .map_err(|e| ClientError::io(format!("job illisible : {e}")))
    }

    /// Suit le job jusqu'à sa fin ; chaque nouvelle ligne de journal va à `out`.
    pub fn follow_job(
        &self,
        id: &str,
        out: &mut dyn FnMut(&str),
    ) -> Result<JobSnapshot, ClientError> {
        let mut next = 0u64;
        loop {
            let v = self.get_json(&format!("/api/jobs/{id}?since={next}"))?;
            let log = &v["log"];
            let start = log["start"].as_u64().unwrap_or(next);
            if start > next {
                out(&format!("… ({} ligne(s) omise(s))", start - next));
            }
            if let Some(lines) = log["lines"].as_array() {
                for l in lines.iter().filter_map(Value::as_str) {
                    out(l);
                }
            }
            next = log["next"].as_u64().unwrap_or(next);
            let job: JobSnapshot = serde_json::from_value(v["job"].clone())
                .map_err(|e| ClientError::io(format!("job illisible : {e}")))?;
            if job.state.is_final() && next >= job.log_lines {
                return Ok(job);
            }
            std::thread::sleep(POLL);
        }
    }
}

/// État du démon par l'API (`GET /api/status`) ; `Err` : cause lisible.
pub fn daemon_status() -> Result<nixos_flakes_core::daemon::DaemonStatus, String> {
    let c = Client::connect().ok_or_else(|| {
        "démon injoignable (non lancé, ou serveur du tableau de bord indisponible)".to_string()
    })?;
    let v = c.get_json("/api/status").map_err(|e| e.error)?;
    serde_json::from_value(v["daemon"].clone()).map_err(|e| format!("réponse illisible : {e}"))
}

/// Code de sortie CLI d'un job terminé.
pub fn exit_code(state: JobState) -> u8 {
    match state {
        JobState::Succeeded => 0,
        JobState::Cancelled => crate::failure::EXIT_CANCELLED,
        _ => crate::failure::EXIT_ERROR,
    }
}

fn parse_response(buf: &[u8]) -> Option<Raw> {
    let split = buf.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&buf[..split]).ok()?;
    let mut lines = head.split("\r\n");
    let status: u16 = lines.next()?.split_whitespace().nth(1)?.parse().ok()?;
    let chunked = lines.any(|l| {
        l.split_once(':').is_some_and(|(k, v)| {
            k.trim().eq_ignore_ascii_case("transfer-encoding")
                && v.trim().eq_ignore_ascii_case("chunked")
        })
    });
    let rest = &buf[split + 4..];
    let body = if chunked {
        dechunk(rest)?
    } else {
        rest.to_vec()
    };
    Some(Raw { status, body })
}

fn dechunk(mut b: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let eol = b.windows(2).position(|w| w == b"\r\n")?;
        let size_txt = std::str::from_utf8(&b[..eol]).ok()?;
        let size = usize::from_str_radix(size_txt.split(';').next()?.trim(), 16).ok()?;
        b = &b[eol + 2..];
        if size == 0 {
            return Some(out);
        }
        out.extend_from_slice(b.get(..size)?);
        b = b.get(size + 2..)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn responses_are_parsed() {
        let r = parse_response(b"HTTP/1.1 202 Accepted\r\ncontent-length: 2\r\n\r\n{}").unwrap();
        assert_eq!((r.status, r.body.as_slice()), (202, &b"{}"[..]));
        let r = parse_response(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n",
        )
        .unwrap();
        assert_eq!(r.body, b"abcde");
        assert!(parse_response(b"pas http").is_none());
    }

    #[test]
    fn only_loopback_urls_are_accepted() {
        let f = |url: &str| DashboardFile {
            url: url.into(),
            token: "t".into(),
            pid: 1,
        };
        let c = Client::from_file(&f("http://127.0.0.1:7319")).unwrap();
        assert_eq!(c.base_url(), "http://127.0.0.1:7319");
        assert!(Client::from_file(&f("http://10.0.0.1:7319")).is_none());
        assert!(Client::from_file(&f("https://127.0.0.1:7319")).is_none());
    }

    #[test]
    fn job_exit_codes() {
        assert_eq!(exit_code(JobState::Succeeded), 0);
        assert_eq!(exit_code(JobState::Cancelled), 3);
        assert_eq!(exit_code(JobState::RolledBack), 1);
    }
}
