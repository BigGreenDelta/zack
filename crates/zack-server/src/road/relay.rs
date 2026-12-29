//! The relay between the computers of a person. It passes on packets that it cannot read.
//!
//! The way into axum follows `iroh-relay/tests/relay_axum.rs` of iroh 1.7.0, Copyright 2025 N0, INC.,
//! licensed under MIT or Apache-2.0. Changed: one room per person, limits, and who may come in.
use axum::{
    body::Bytes,
    extract::{
        FromRequestParts, Request, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{StatusCode, request::Parts},
    response::Response,
    routing::{Router, get},
};
use futures_util::{Sink, Stream};
use iroh_base::{EndpointId, RelayUrl};
use iroh_relay::{
    ExportKeyingMaterial, KeyCache,
    http::{CLIENT_AUTH_HEADER, ProtocolVersion},
    protos::{
        handshake::{self, RelayUrls},
        streams::StreamError,
    },
    server::{
        Access, AccessControl, ClientRequest, ConnectionId, DynAccessControl, Metrics,
        client::Config, clients::Clients, streams::RelayedStream,
    },
};
use sqlx::PgPool;
use std::{
    collections::HashMap,
    pin::Pin,
    sync::{Arc, Mutex, OnceLock, Weak},
    task::{Context, Poll},
    time::Duration,
};
use tokio::{sync::Notify, time::timeout};
use zack_core::{Tx, machines};
use zack_proto::{ErrorCode, Id, road::Key};

/// How often the relay asks whether those inside may still be there.
const AGAIN: Duration = Duration::from_secs(10);
const HANDSHAKE: Duration = Duration::from_secs(30);
const MESSAGE: usize = 1024 * 1024;
/// A computer has one. While it reconnects it can have more for a moment.
const EACH: usize = 4;

type Rooms = HashMap<Key, Id>;
/// Where it is written which computer may be in which room.
struct Book {
    pool: PgPool,
    home: Option<Id>,
}
impl Book {
    async fn open(&self) -> Result<(Tx<'static>, Id), ErrorCode> {
        let mut tx = self.pool.begin().await.map_err(crate::db)?;
        let home = match self.home {
            Some(home) => home,
            None => sqlx::query_scalar("SELECT id FROM workspaces ORDER BY created_at,id LIMIT 1")
                .fetch_optional(&mut *tx)
                .await
                .map_err(crate::db)?
                .ok_or(ErrorCode::NotFound)?,
        };
        crate::set_scope(&mut tx, home, Id::nil()).await?;
        Ok((tx, home))
    }
    async fn rooms(&self, keys: &[Key]) -> Result<Rooms, ErrorCode> {
        let (mut tx, home) = self.open().await?;
        machines::rooms(&mut tx, home, keys).await
    }
    async fn looked(&self, key: &Key) -> Result<(), ErrorCode> {
        let (mut tx, home) = self.open().await?;
        machines::looked(&mut tx, home, key).await?;
        tx.commit().await.map_err(crate::db)
    }
}

pub struct Relay {
    book: Book,
    urls: RelayUrls,
    cache: KeyCache,
    metrics: Arc<Metrics>,
    /// A packet only finds a computer in the same room, so another person's has no way.
    rooms: Mutex<HashMap<Id, Clients>>,
    here: Mutex<HashMap<Key, (Id, Vec<ConnectionId>)>>,
    again: Notify,
}
impl std::fmt::Debug for Relay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Relay")
    }
}
impl Relay {
    /// `address` is where computers reach it, for example `https://zack.example.com/road/`. The
    /// handshake is bound to it, so a relay in the middle cannot pass one on.
    pub fn new(pool: PgPool, home: Option<Id>, address: &str) -> Result<Arc<Self>, String> {
        let url: RelayUrl = address
            .parse()
            .map_err(|_| format!("{address} is no address for a relay"))?;
        let relay = Arc::new(Self {
            book: Book { pool, home },
            urls: RelayUrls::new([url]).map_err(|error| error.to_string())?,
            cache: KeyCache::new(1024),
            metrics: Arc::default(),
            rooms: Mutex::default(),
            here: Mutex::default(),
            again: Notify::new(),
        });
        tokio::spawn(watch(Arc::downgrade(&relay)));
        Ok(relay)
    }
    pub fn online(&self, key: &Key) -> bool {
        crate::lock(&self.here).contains_key(key)
    }
    /// Somebody may have lost the right to be here.
    pub fn check(&self) {
        self.again.notify_one();
    }
    /// Throws out whoever may no longer be here. Without an answer they stay: every computer ends
    /// what others do on it by itself when it hears nothing from the server.
    async fn sweep(&self) {
        let here: Vec<Key> = crate::lock(&self.here).keys().copied().collect();
        if here.is_empty() {
            return;
        }
        let Ok(rooms) = self.book.rooms(&here).await else {
            return;
        };
        for key in here {
            let Some((room, _)) = crate::lock(&self.here).get(&key).cloned() else {
                continue;
            };
            if rooms.get(&key) == Some(&room) {
                continue;
            }
            tracing::info!(target: "security", %key, "a computer lost its way to the others");
            if let (Ok(id), Some(clients)) = (
                EndpointId::from_bytes(&key.0),
                crate::lock(&self.rooms).get(&room),
            ) {
                clients.disconnect(id, None);
            }
        }
    }
}
async fn watch(relay: Weak<Relay>) {
    loop {
        {
            let Some(relay) = relay.upgrade() else { return };
            let _ = timeout(AGAIN, relay.again.notified()).await;
        }
        let Some(relay) = relay.upgrade() else { return };
        relay.sweep().await;
    }
}

/// Lets one connection in, and remembers its room for it.
#[derive(Debug)]
struct Gate {
    relay: Arc<Relay>,
    room: OnceLock<Id>,
}
fn key(id: EndpointId) -> Key {
    Key(*id.as_bytes())
}
impl AccessControl for Gate {
    async fn on_connect(&self, request: &ClientRequest) -> Access {
        let key = key(request.endpoint_id());
        let deny = |why: &str| Access::Deny {
            reason: Some(why.into()),
        };
        let room = match self.relay.book.rooms(&[key]).await {
            Ok(rooms) => rooms.get(&key).copied(),
            Err(_) => return deny("Try again in a moment."),
        };
        let Some(room) = room else {
            let _ = self.relay.book.looked(&key).await;
            return deny("This computer is not connected to this server.");
        };
        let mut here = crate::lock(&self.relay.here);
        let (_, open) = here.entry(key).or_insert((room, vec![]));
        if open.len() >= EACH {
            return deny("This computer is connected too often.");
        }
        open.push(request.connection_id());
        let _ = self.room.set(room);
        Access::Allow
    }
    fn on_disconnect(&self, id: EndpointId, connection: ConnectionId) {
        let mut here = crate::lock(&self.relay.here);
        if let Some((_, open)) = here.get_mut(&key(id)) {
            open.retain(|c| *c != connection);
            if open.is_empty() {
                here.remove(&key(id));
            }
        }
    }
}

/// Below `/road`.
pub fn router(relay: Arc<Relay>) -> Router {
    Router::new()
        .route("/relay", get(enter))
        .route("/ping", get(async || StatusCode::OK))
        .with_state(relay)
}
async fn enter(State(relay): State<Arc<Relay>>, request: Request) -> Result<Response, StatusCode> {
    let (mut parts, _) = request.into_parts();
    let ws = WebSocketUpgrade::from_request_parts(&mut parts, &relay)
        .await
        .map_err(|_| StatusCode::BAD_REQUEST)?
        .protocols([ProtocolVersion::V3.to_str()])
        .max_message_size(MESSAGE)
        .max_frame_size(MESSAGE);
    Ok(ws.on_upgrade(
        async |socket| match timeout(HANDSHAKE, admit(socket, relay, parts)).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => tracing::debug!(%error, "relay handshake"),
            Err(_) => tracing::debug!("relay handshake took too long"),
        },
    ))
}
async fn admit(
    socket: WebSocket,
    relay: Arc<Relay>,
    parts: Parts,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut socket = Socket(Box::pin(socket));
    let header = parts.headers.get(CLIENT_AUTH_HEADER).cloned();
    let proven = handshake::serverside_url_bound(&mut socket, header, &relay.urls).await?;
    let request = ClientRequest::new(proven.client_key, ProtocolVersion::V3, parts);
    let gate = Arc::new(Gate {
        relay: relay.clone(),
        room: OnceLock::new(),
    });
    let access: Arc<dyn DynAccessControl> = gate.clone();
    let guard = proven
        .authorize_with(&request, &access, &mut socket)
        .await?;
    let room = *gate.room.get().ok_or("no room")?;
    let stream = RelayedStream::new(socket, relay.cache.clone());
    let config = Config::new(guard, stream, ProtocolVersion::V3);
    let clients = crate::lock(&relay.rooms).entry(room).or_default().clone();
    clients.register(config, relay.metrics.clone());
    // Whoever lost the right between the question and now was not in the room yet.
    relay.check();
    Ok(())
}

/// The WebSocket of axum as the relay wants it: only its binary messages.
struct Socket(Pin<Box<WebSocket>>);
impl Stream for Socket {
    type Item = Result<Bytes, StreamError>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        loop {
            return Poll::Ready(match std::task::ready!(self.0.as_mut().poll_next(cx)) {
                Some(Ok(Message::Binary(data))) => Some(Ok(data)),
                Some(Ok(Message::Close(_))) | None => None,
                Some(Ok(_)) => continue,
                Some(Err(error)) => Some(Err(StreamError::from_std(error))),
            });
        }
    }
}
impl Sink<Bytes> for Socket {
    type Error = StreamError;
    fn poll_ready(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<(), StreamError>> {
        self.0
            .as_mut()
            .poll_ready(cx)
            .map_err(StreamError::from_std)
    }
    fn start_send(mut self: Pin<&mut Self>, data: Bytes) -> Result<(), StreamError> {
        let sent = self.0.as_mut().start_send(Message::Binary(data));
        sent.map_err(StreamError::from_std)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<(), StreamError>> {
        self.0
            .as_mut()
            .poll_flush(cx)
            .map_err(StreamError::from_std)
    }
    fn poll_close(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<(), StreamError>> {
        self.0
            .as_mut()
            .poll_close(cx)
            .map_err(StreamError::from_std)
    }
}
/// TLS ends before axum, so the handshake signs a challenge of the relay.
impl ExportKeyingMaterial for Socket {
    fn export_keying_material<T: AsMut<[u8]>>(
        &self,
        _: T,
        _: &[u8],
        _: Option<&[u8]>,
    ) -> Option<T> {
        None
    }
}
