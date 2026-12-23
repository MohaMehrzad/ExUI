//! Development only: forwards every non-API request (including the HMR WebSocket) to `next dev`,
//! so development is single-origin like production (cookies, auth and Host checks behave the same).

use axum::body::Body;
use axum::extract::Request;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::{StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite;

pub struct DevProxy {
    origin: String,
    client: reqwest::Client,
}

const HOP_BY_HOP: &[&str] = &[
    "connection",
    "keep-alive",
    "transfer-encoding",
    "upgrade",
    "host",
    "content-length",
];

impl DevProxy {
    pub fn new(origin: String) -> Self {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("http client");
        Self {
            origin: origin.trim_end_matches('/').to_owned(),
            client,
        }
    }

    pub async fn http(&self, req: Request) -> Response {
        let path = req
            .uri()
            .path_and_query()
            .map(|p| p.as_str())
            .unwrap_or("/")
            .to_owned();
        let method = req.method().clone();
        let mut builder = self
            .client
            .request(method, format!("{}{path}", self.origin));
        for (k, v) in req.headers() {
            if HOP_BY_HOP.contains(&k.as_str()) {
                continue;
            }
            if k == header::ORIGIN || k == header::REFERER {
                // next dev rejects cross-origin dev requests; present them as same-origin.
                builder = builder.header(k, self.origin.as_str());
                continue;
            }
            builder = builder.header(k, v);
        }
        let body = axum::body::to_bytes(req.into_body(), 64 * 1024 * 1024)
            .await
            .unwrap_or_default();
        match builder.body(body).send().await {
            Ok(upstream) => {
                let mut resp = Response::builder().status(upstream.status().as_u16());
                for (k, v) in upstream.headers() {
                    if !HOP_BY_HOP.contains(&k.as_str()) {
                        resp = resp.header(k.as_str(), v.as_bytes());
                    }
                }
                resp.body(Body::from_stream(upstream.bytes_stream()))
                    .unwrap_or_else(|_| StatusCode::BAD_GATEWAY.into_response())
            }
            Err(e) => (
                StatusCode::BAD_GATEWAY,
                format!("next dev is not reachable at {}: {e}", self.origin),
            )
                .into_response(),
        }
    }

    pub fn websocket(&self, ws: WebSocketUpgrade, uri: Uri) -> Response {
        let target = format!(
            "{}{}",
            self.origin.replacen("http", "ws", 1),
            uri.path_and_query().map(|p| p.as_str()).unwrap_or("/")
        );
        ws.on_upgrade(move |socket| async move {
            if let Err(e) = bridge(socket, target).await {
                tracing::debug!(error = %e, "dev websocket proxy closed");
            }
        })
    }
}

async fn bridge(client: WebSocket, target: String) -> anyhow::Result<()> {
    let (upstream, _) = tokio_tungstenite::connect_async(target).await?;
    let (mut up_tx, mut up_rx) = upstream.split();
    let (mut cl_tx, mut cl_rx) = client.split();
    let to_upstream = async {
        while let Some(Ok(msg)) = cl_rx.next().await {
            let out = match msg {
                Message::Text(t) => tungstenite::Message::Text(t.as_str().into()),
                Message::Binary(b) => tungstenite::Message::Binary(b),
                Message::Ping(b) => tungstenite::Message::Ping(b),
                Message::Pong(b) => tungstenite::Message::Pong(b),
                Message::Close(_) => break,
            };
            if up_tx.send(out).await.is_err() {
                break;
            }
        }
    };
    let to_client = async {
        while let Some(Ok(msg)) = up_rx.next().await {
            let out = match msg {
                tungstenite::Message::Text(t) => Message::Text(t.as_str().into()),
                tungstenite::Message::Binary(b) => Message::Binary(b),
                tungstenite::Message::Ping(b) => Message::Ping(b),
                tungstenite::Message::Pong(b) => Message::Pong(b),
                tungstenite::Message::Close(_) => break,
                tungstenite::Message::Frame(_) => continue,
            };
            if cl_tx.send(out).await.is_err() {
                break;
            }
        }
    };
    tokio::select! { _ = to_upstream => {}, _ = to_client => {} }
    Ok(())
}
