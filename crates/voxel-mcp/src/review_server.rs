//! Serves review pages (voxel_api reviews.rs) to a browser on this
//! computer, or on the same Wi-Fi when asked, and takes the answers back.
//! Every page has an unguessable address; nothing else is served.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde::Deserialize;
use serde_json::json;
use voxel_api::session::reviews::{ReviewAnswerFor, ReviewDesk};
use voxel_api::{ApiError, ApiResult, ErrorCode};

/// Largest answer post: 60 items with full notes fit.
const MAX_POST: usize = 1 << 20;

type Pages = Arc<Mutex<HashMap<String, ReviewDesk>>>;

/// The page server of one engine process; starts with the first page.
#[derive(Clone, Default)]
pub struct ReviewServer {
    pages: Pages,
    here: Arc<tokio::sync::Mutex<Option<SocketAddr>>>,
    wifi: Arc<tokio::sync::Mutex<Option<SocketAddr>>>,
}

/// 128 random bits. Each `RandomState` is keyed from the system's
/// randomness; hashing nothing with two of them gives keyed output.
fn token() -> String {
    use std::hash::{BuildHasher, Hasher};
    let r = || {
        std::thread::spawn(|| std::collections::hash_map::RandomState::new().build_hasher().finish())
            .join()
            .unwrap_or_default()
    };
    format!("{:016x}{:016x}", r(), r())
}

/// This computer's address on its network. Connecting a UDP socket sends
/// nothing; it only picks the way out.
fn lan_ip() -> Option<IpAddr> {
    let s = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    s.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

impl ReviewServer {
    /// Serve a round's page: its address here, and on the network if
    /// `phone`. The same round keeps its address while the engine runs.
    pub async fn serve(&self, desk: ReviewDesk, phone: bool) -> ApiResult<(String, Option<String>)> {
        let token = {
            let mut pages = self.pages.lock().unwrap_or_else(|e| e.into_inner());
            match pages.iter().find(|(_, d)| **d == desk) {
                Some((t, _)) => t.clone(),
                None => {
                    let t = token();
                    pages.insert(t.clone(), desk);
                    t
                }
            }
        };
        let here = self.listen(&self.here, Ipv4Addr::LOCALHOST).await?;
        let url = format!("http://127.0.0.1:{}/r/{token}/", here.port());
        if !phone {
            return Ok((url, None));
        }
        let ip = lan_ip().ok_or_else(|| {
            ApiError::new(
                ErrorCode::FailedPrecondition,
                "this computer is not on a network a phone could reach",
            )
            .with_field("phone")
            .with_hint("send the person the page file instead; they copy their answers back to you")
        })?;
        let wifi = self.listen(&self.wifi, Ipv4Addr::UNSPECIFIED).await?;
        Ok((url, Some(format!("http://{}/r/{token}/", SocketAddr::new(ip, wifi.port())))))
    }

    async fn listen(&self, slot: &tokio::sync::Mutex<Option<SocketAddr>>, ip: Ipv4Addr) -> ApiResult<SocketAddr> {
        let mut slot = slot.lock().await;
        if let Some(a) = *slot {
            return Ok(a);
        }
        let io = |e: std::io::Error| ApiError::new(ErrorCode::Io, format!("cannot serve the page: {e}"));
        let l = tokio::net::TcpListener::bind((ip, 0)).await.map_err(io)?;
        let a = l.local_addr().map_err(io)?;
        let app = Router::new()
            .route("/r/{token}/", get(page))
            .route("/r/{token}/answers", get(answers).post(answer))
            .layer(axum::extract::DefaultBodyLimit::max(MAX_POST))
            .with_state(self.pages.clone());
        tokio::spawn(async move {
            let _ = axum::serve(l, app).await;
        });
        *slot = Some(a);
        Ok(a)
    }
}

fn desk(pages: &Pages, token: &str) -> Option<ReviewDesk> {
    pages.lock().unwrap_or_else(|e| e.into_inner()).get(token).cloned()
}

fn no_page() -> Response {
    (
        StatusCode::NOT_FOUND,
        "This review is not open any more. Ask your AI to show it again.",
    )
        .into_response()
}

fn json_reply(status: StatusCode, v: serde_json::Value) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, "application/json"), (header::CACHE_CONTROL, "no-store")],
        v.to_string(),
    )
        .into_response()
}

fn failed(e: ApiError) -> Response {
    let status = if e.code == ErrorCode::Io {
        StatusCode::INTERNAL_SERVER_ERROR
    } else {
        StatusCode::BAD_REQUEST
    };
    json_reply(status, json!({"error": e.message, "hint": e.hint}))
}

async fn page(State(pages): State<Pages>, Path(token): Path<String>) -> Response {
    let Some(d) = desk(&pages, &token) else {
        return no_page();
    };
    match tokio::fs::read(d.page_path()).await {
        Ok(html) => (
            [
                (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                (header::CACHE_CONTROL, "no-store"),
                (header::REFERRER_POLICY, "no-referrer"),
                (header::X_FRAME_OPTIONS, "DENY"),
                // The page is one file: it loads nothing from elsewhere.
                (
                    header::CONTENT_SECURITY_POLICY,
                    "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src blob:; media-src blob:; connect-src 'self'",
                ),
            ],
            html,
        )
            .into_response(),
        Err(_) => no_page(),
    }
}

/// `by=Jos%C3%A9` from a query string.
fn by_of(q: Option<String>) -> String {
    let q = q.unwrap_or_default();
    let raw = q.split('&').find_map(|p| p.strip_prefix("by=")).unwrap_or("").replace('+', " ");
    let b = raw.as_bytes();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < b.len() {
        let code = (b[i] == b'%')
            .then(|| raw.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()))
            .flatten();
        out.push(code.unwrap_or(b[i]));
        i += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

async fn answers(State(pages): State<Pages>, Path(token): Path<String>, RawQuery(q): RawQuery) -> Response {
    let Some(d) = desk(&pages, &token) else {
        return no_page();
    };
    match d.answers_by(&by_of(q)) {
        Ok(a) => json_reply(StatusCode::OK, json!({"review": d.name, "round": d.round, "answers": a})),
        Err(e) => failed(e),
    }
}

async fn answer(State(pages): State<Pages>, Path(token): Path<String>, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Post {
        #[serde(default)]
        by: String,
        answers: Vec<ReviewAnswerFor>,
    }
    let Some(d) = desk(&pages, &token) else {
        return no_page();
    };
    let p: Post = match serde_json::from_slice(&body) {
        Ok(p) => p,
        Err(e) => return failed(ApiError::invalid("answers", e.to_string())),
    };
    match tokio::task::spawn_blocking(move || d.answer(Some(&p.by), &p.answers)).await {
        Ok(Ok(())) => json_reply(StatusCode::OK, json!({"saved": true})),
        Ok(Err(e)) => failed(e),
        Err(e) => failed(ApiError::internal(e.to_string())),
    }
}

/// Show an address in the person's browser.
pub fn open_browser(url: &str) -> std::io::Result<()> {
    use std::process::{Command, Stdio};
    let mut c = if cfg!(target_os = "macos") {
        Command::new("open")
    } else if cfg!(target_os = "windows") {
        let mut c = Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    } else {
        Command::new("xdg-open")
    };
    // Nothing may write to our stdout: it carries MCP.
    let mut child = c
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_come_out_of_the_query() {
        assert_eq!(super::by_of(Some("by=Jos%C3%A9+B%26".into())), "José B&");
        assert_eq!(super::by_of(Some("by=%é%4".into())), "%é%4");
        assert_eq!(super::by_of(None), "");
    }

    #[test]
    fn tokens_differ() {
        let t: std::collections::BTreeSet<String> = (0..50).map(|_| super::token()).collect();
        assert_eq!(t.len(), 50);
        assert!(t.iter().all(|t| t.len() == 32));
    }
}
