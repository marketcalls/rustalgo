//! Kite WebSocket supervisor (owner: AGENT STREAM). Spec section 6.
//!
//! One task owns one socket `wss://ws.kite.trade?api_key=..&access_token=..`
//! (never log the URL). States: `idle`, `connecting`, `live`, `backoff`,
//! `authRejected`, published as `MdStatusChanged`.
//!
//! - Reconnect backoff after a disconnect: 1, 2, 4, 8, 16, then 30 s while the
//!   session is active. The counter resets (and `FeedReconnected` is published
//!   on a reconnect) only after the first market data packet, or once the
//!   socket has stayed open for [`STABLE_AFTER`]. Heartbeats and text frames
//!   alone do not reset it, so a socket that Kite accepts and then closes
//!   keeps backing off instead of reconnecting every second.
//! - A read timeout of 10 s with no frame (Kite sends 1-byte heartbeats) closes
//!   and reconnects.
//! - A handshake 403 asks the session to check the token and waits for the
//!   verdict. When the session is gone, the session ends the feed. When the
//!   session is valid (Kite refuses the socket for another reason, for example
//!   the API key already holds its 3 feed connections), the supervisor stops
//!   reconnecting and stays `authRejected` with an explanation until the next
//!   `Connect` (login) or `Retry` (the main window gains focus).
//! - On every new socket, resend the whole desired subscription set in chunks
//!   of 200 tokens with modes; publish `FeedReconnected` on the first frame of a
//!   reconnect (not the first connect).
//! - Binary frames go to `LatestStore::apply`; `order` text frames go to the bus
//!   as `OrderFrameReceived` (lossless) and to the `order_frames` table.
//!
//! The supervisor is driven by commands from `MarketDataHandle`; it never polls.

use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicI64, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use arc_swap::ArcSwap;
use futures_util::{Sink, SinkExt, StreamExt};
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::{self, Message};

use crate::clock::SharedClock;
use crate::db::Db;
use crate::events::{AppEvent, EventBus};
use crate::market::latest::LatestStore;
use crate::types::{MdMode, MdState, MdStatus, Mode, Severity};

use super::parser::{self, PacketError, TextMessage};
use super::KiteAuth;

/// Backoff schedule in seconds; the last value repeats.
pub const BACKOFF_SECS: [u64; 6] = [1, 2, 4, 8, 16, 30];

/// Read timeout: no frame for this long closes and reconnects.
pub const READ_TIMEOUT: Duration = Duration::from_secs(10);

/// Handshake timeout for one connection attempt.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// A socket open this long counts as healthy even without market data.
pub const STABLE_AFTER: Duration = Duration::from_secs(30);

/// Shown when Kite refuses the socket although `/user/profile` succeeds.
pub const FEED_REFUSED_MESSAGE: &str = "Kite refused the market data connection although the session is valid. \
Close other apps using this API key (Kite allows 3 feed connections) or check that the Kite Connect app includes \
live market data. The feed tries again when you return to this window or log in again.";

/// Tokens per subscribe or mode message.
pub const SUBSCRIBE_CHUNK: usize = 200;

/// Backoff delay before attempt `attempt` (1 based).
pub fn backoff_delay(attempt: u32) -> Duration {
    let i = (attempt.max(1) as usize - 1).min(BACKOFF_SECS.len() - 1);
    Duration::from_secs(BACKOFF_SECS[i])
}

/// Commands from `MarketDataHandle` to the supervisor.
#[derive(Debug)]
pub enum TickerCommand {
    /// Connect (or reconnect) with these credentials. Sent on `SessionActivated`.
    Connect { auth: std::sync::Arc<KiteAuth> },
    /// Close the socket and stay idle. Sent on `SessionEnded` and logout.
    Disconnect,
    /// Subscribe tokens and set their modes (already merged by `SubscriptionBook`).
    Subscribe { tokens: Vec<(u32, MdMode)> },
    /// Unsubscribe tokens that lost their last owner.
    Unsubscribe { tokens: Vec<u32> },
    /// A triggering event (main window focus). Reconnects only when the
    /// supervisor stopped after Kite refused the socket of a valid session;
    /// ignored in every other state.
    Retry,
}

/// Handle to the supervisor task.
#[derive(Clone)]
pub struct TickerHandle {
    tx: mpsc::UnboundedSender<TickerCommand>,
}

impl TickerHandle {
    /// Sends a command; returns false when the supervisor has stopped.
    pub fn send(&self, cmd: TickerCommand) -> bool {
        self.tx.send(cmd).is_ok()
    }

    /// Creates a handle and the receiver the supervisor task will own.
    pub fn channel() -> (TickerHandle, mpsc::UnboundedReceiver<TickerCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (TickerHandle { tx }, rx)
    }
}

/// Feed status shared by the supervisor (state) and the market facade
/// (subscription count). Visible changes are published as `MdStatusChanged`;
/// the time of the last frame is kept in an atomic and is not published on
/// every frame (the UI reads it with `get_md_status` and from status events).
pub struct FeedStatus {
    status: ArcSwap<MdStatus>,
    last_frame_at_ms: AtomicI64,
    subscription_count: AtomicU32,
    bus: EventBus,
}

impl FeedStatus {
    pub fn new(bus: EventBus) -> Arc<FeedStatus> {
        Arc::new(FeedStatus {
            status: ArcSwap::from_pointee(MdStatus::default()),
            last_frame_at_ms: AtomicI64::new(0),
            subscription_count: AtomicU32::new(0),
            bus,
        })
    }

    /// Current status with the latest frame time and subscription count.
    pub fn snapshot(&self) -> MdStatus {
        let mut s = self.status.load().as_ref().clone();
        let last = self.last_frame_at_ms.load(Ordering::Relaxed);
        s.last_frame_at_ms = (last > 0).then_some(last);
        s.subscription_count = self.subscription_count.load(Ordering::Relaxed);
        s
    }

    /// Changes the status and publishes it when something visible changed.
    pub fn update(&self, f: impl FnOnce(&mut MdStatus)) {
        let old = self.status.load_full();
        let mut next = old.as_ref().clone();
        f(&mut next);
        if next != *old {
            self.status.store(Arc::new(next));
            self.publish();
        }
    }

    /// Records a received frame (any kind, heartbeats included).
    pub fn frame(&self, at_ms: i64) {
        self.last_frame_at_ms.store(at_ms, Ordering::Relaxed);
    }

    /// Sets the subscription count and publishes when it changed.
    pub fn set_subscription_count(&self, n: u32) {
        if self.subscription_count.swap(n, Ordering::Relaxed) != n {
            self.publish();
        }
    }

    fn publish(&self) {
        self.bus.publish(None, AppEvent::MdStatusChanged(self.snapshot()));
    }
}

/// The desired subscription set with effective modes (resent on every socket).
pub type DesiredFn = Arc<dyn Fn() -> Vec<(u32, MdMode)> + Send + Sync>;
/// Called with the session generation when the handshake is refused with 403.
/// The receiver resolves to `true` when the session check passed (the token is
/// valid), `false` when it failed; it is dropped when the check is moot (the
/// session already changed).
pub type AuthRejectedFn = Arc<dyn Fn(u64) -> tokio::sync::oneshot::Receiver<bool> + Send + Sync>;

/// Everything the supervisor needs.
#[derive(Clone)]
pub struct TickerDeps {
    pub bus: EventBus,
    pub clock: SharedClock,
    pub latest: Arc<LatestStore>,
    pub status: Arc<FeedStatus>,
    pub desired: DesiredFn,
    pub on_auth_rejected: AuthRejectedFn,
    /// Where `order` frames are recorded (`order_frames`); `None` in tests.
    pub db: Option<Db>,
    /// Base URL, [`super::client::WS_URL`] in the app.
    pub ws_url: String,
}

/// Builds the socket URL. The result carries the access token: never log it.
fn socket_url(base: &str, auth: &KiteAuth) -> Option<String> {
    let mut u = url::Url::parse(base).ok()?;
    u.query_pairs_mut().append_pair("api_key", &auth.api_key).append_pair("access_token", auth.access_token.as_str());
    Some(u.to_string())
}

/// What the supervisor does next.
enum Next {
    Idle,
    Connect,
    Backoff { auth_rejected: bool },
    /// Kite refuses the socket of a valid session: wait for `Connect` or `Retry`.
    Parked,
    Stop,
}

/// Starts the supervisor on the current runtime and returns its join handle.
pub fn spawn(deps: TickerDeps, rx: mpsc::UnboundedReceiver<TickerCommand>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(run(deps, rx))
}

/// The supervisor loop. Returns when the command channel closes.
pub async fn run(deps: TickerDeps, rx: mpsc::UnboundedReceiver<TickerCommand>) {
    let mut sup = Supervisor {
        deps,
        rx,
        auth: None,
        attempt: 0,
        sockets_this_session: 0,
        connection: 0,
        logged_segments: HashSet::new(),
        logged_lengths: HashSet::new(),
        logged_truncated: false,
        verdict: None,
    };
    let mut next = Next::Idle;
    loop {
        next = match next {
            Next::Idle => sup.idle().await,
            Next::Connect => sup.connect().await,
            Next::Backoff { auth_rejected } => sup.backoff(auth_rejected).await,
            Next::Parked => sup.parked().await,
            Next::Stop => return,
        };
    }
}

struct Supervisor {
    deps: TickerDeps,
    rx: mpsc::UnboundedReceiver<TickerCommand>,
    auth: Option<Arc<KiteAuth>>,
    /// Consecutive failed attempts; reset by the first market data packet or a
    /// socket that stayed open for [`STABLE_AFTER`].
    attempt: u32,
    /// Sockets opened since the last `Connect` command (more than one means reconnect).
    sockets_this_session: u64,
    /// Sockets opened since start (diagnostics, `FeedReconnected.connection`).
    connection: u64,
    logged_segments: HashSet<u8>,
    logged_lengths: HashSet<usize>,
    logged_truncated: bool,
    /// Pending session check after a handshake 403.
    verdict: Option<tokio::sync::oneshot::Receiver<bool>>,
}

/// Result of handling a command while connecting, backing off or connected.
enum CmdOutcome {
    /// Keep going in the current phase (subscription commands outside a socket
    /// are covered by the full resend on the next socket).
    Continue,
    Leave(Next),
}

impl Supervisor {
    fn now_ms(&self) -> i64 {
        self.deps.clock.now_utc_ms()
    }

    /// Handles session-level commands (shared by every phase).
    fn on_session_cmd(&mut self, cmd: Option<TickerCommand>) -> CmdOutcome {
        match cmd {
            None => CmdOutcome::Leave(Next::Stop),
            Some(TickerCommand::Disconnect) => {
                self.auth = None;
                self.verdict = None;
                CmdOutcome::Leave(Next::Idle)
            }
            Some(TickerCommand::Connect { auth }) => {
                self.auth = Some(auth);
                self.attempt = 0;
                self.sockets_this_session = 0;
                self.verdict = None;
                CmdOutcome::Leave(Next::Connect)
            }
            Some(TickerCommand::Subscribe { .. })
            | Some(TickerCommand::Unsubscribe { .. })
            | Some(TickerCommand::Retry) => CmdOutcome::Continue,
        }
    }

    async fn idle(&mut self) -> Next {
        self.deps.status.update(|s| {
            *s = MdStatus { state: MdState::Idle, ..MdStatus::default() };
        });
        loop {
            let cmd = self.rx.recv().await;
            if let CmdOutcome::Leave(next) = self.on_session_cmd(cmd) {
                return next;
            }
        }
    }

    async fn backoff(&mut self, auth_rejected: bool) -> Next {
        if self.auth.is_none() {
            return Next::Idle;
        }
        // After a handshake 403, wait for the session check before retrying:
        // no reconnect (and no second profile call) while it is in flight.
        if let Some(mut verdict) = self.verdict.take() {
            self.deps.status.update(|s| {
                s.state = MdState::AuthRejected;
                s.connected_at_ms = None;
                s.message = Some("Kite refused the feed connection. The session is being checked.".into());
            });
            let valid = loop {
                tokio::select! {
                    v = &mut verdict => break v.unwrap_or(false),
                    cmd = self.rx.recv() => {
                        if let CmdOutcome::Leave(next) = self.on_session_cmd(cmd) {
                            return next;
                        }
                    }
                }
            };
            if valid {
                tracing::warn!("kite refuses the feed although the session is valid; the feed stops retrying");
                return Next::Parked;
            }
        }
        self.attempt = self.attempt.saturating_add(1);
        let delay = backoff_delay(self.attempt);
        let attempt = self.attempt;
        self.deps.status.update(|s| {
            s.state = if auth_rejected { MdState::AuthRejected } else { MdState::Backoff };
            s.reconnect_attempt = attempt;
            s.connected_at_ms = None;
            s.message = Some(if auth_rejected {
                format!("Kite refused the feed connection. Retrying in {} s.", delay.as_secs())
            } else {
                format!("The feed disconnected. Reconnecting in {} s (attempt {attempt}).", delay.as_secs())
            });
        });
        // One-shot backoff timer armed by the disconnect.
        let sleep = tokio::time::sleep(delay);
        tokio::pin!(sleep);
        loop {
            tokio::select! {
                _ = &mut sleep => return Next::Connect,
                cmd = self.rx.recv() => {
                    if let CmdOutcome::Leave(next) = self.on_session_cmd(cmd) {
                        return next;
                    }
                }
            }
        }
    }

    /// Kite refuses the socket of a valid session. Reconnecting would only
    /// repeat the refusal, so wait for a new session or a triggering event.
    async fn parked(&mut self) -> Next {
        if self.auth.is_none() {
            return Next::Idle;
        }
        self.deps.status.update(|s| {
            s.state = MdState::AuthRejected;
            s.connected_at_ms = None;
            s.message = Some(FEED_REFUSED_MESSAGE.into());
        });
        self.deps.bus.alert(
            Some(Mode::Live),
            Severity::Critical,
            "Kite refused the market data connection.",
            Some(FEED_REFUSED_MESSAGE.into()),
        );
        loop {
            match self.rx.recv().await {
                Some(TickerCommand::Retry) => return Next::Connect,
                other => {
                    if let CmdOutcome::Leave(next) = self.on_session_cmd(other) {
                        return next;
                    }
                }
            }
        }
    }

    async fn connect(&mut self) -> Next {
        let Some(auth) = self.auth.clone() else { return Next::Idle };
        let attempt = self.attempt;
        self.deps.status.update(|s| {
            s.state = MdState::Connecting;
            s.reconnect_attempt = attempt;
            s.connected_at_ms = None;
            s.message = Some("Connecting to the Kite feed.".into());
        });
        let Some(url) = socket_url(&self.deps.ws_url, &auth) else {
            tracing::error!("the feed URL could not be built");
            return Next::Backoff { auth_rejected: false };
        };
        let connecting = tokio::time::timeout(CONNECT_TIMEOUT, tokio_tungstenite::connect_async(url));
        tokio::pin!(connecting);
        let result = loop {
            tokio::select! {
                r = &mut connecting => break r,
                cmd = self.rx.recv() => {
                    if let CmdOutcome::Leave(next) = self.on_session_cmd(cmd) {
                        return next;
                    }
                }
            }
        };
        match result {
            Ok(Ok((ws, _response))) => self.run_socket(ws).await,
            Ok(Err(tungstenite::Error::Http(resp))) if resp.status().as_u16() == 403 => {
                tracing::warn!("feed handshake refused with HTTP 403; asking the session to check the token");
                self.verdict = Some((self.deps.on_auth_rejected)(auth.generation));
                Next::Backoff { auth_rejected: true }
            }
            Ok(Err(e)) => {
                tracing::warn!(reason = %describe(&e), "feed connection failed");
                Next::Backoff { auth_rejected: false }
            }
            Err(_) => {
                tracing::warn!("feed connection timed out");
                Next::Backoff { auth_rejected: false }
            }
        }
    }

    async fn run_socket<S>(&mut self, ws: tokio_tungstenite::WebSocketStream<S>) -> Next
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    {
        self.connection += 1;
        self.sockets_this_session += 1;
        let reconnect = self.sockets_this_session > 1;
        let connection = self.connection;
        let (mut sink, mut stream) = ws.split();

        // Resend the whole desired set on every new socket.
        let desired = (self.deps.desired)();
        if !send_subscribe(&mut sink, &desired).await {
            return Next::Backoff { auth_rejected: false };
        }
        let now = self.now_ms();
        self.deps.status.update(|s| {
            s.state = MdState::Live;
            s.connected_at_ms = Some(now);
            s.message = None;
        });
        tracing::info!(connection, tokens = desired.len(), reconnect, "feed connected");

        let mut healthy = false;
        let opened = Instant::now();
        let mut last_frame = Instant::now();
        loop {
            // Socket read timeout: 10 s without any frame (heartbeats count).
            let deadline = tokio::time::sleep_until(last_frame + READ_TIMEOUT);
            tokio::select! {
                biased;
                cmd = self.rx.recv() => {
                    match cmd {
                        Some(TickerCommand::Subscribe { tokens }) => {
                            if !send_subscribe(&mut sink, &tokens).await {
                                return Next::Backoff { auth_rejected: false };
                            }
                        }
                        Some(TickerCommand::Unsubscribe { tokens }) => {
                            if !send_unsubscribe(&mut sink, &tokens).await {
                                return Next::Backoff { auth_rejected: false };
                            }
                        }
                        Some(TickerCommand::Retry) => {}
                        other => {
                            let _ = sink.close().await;
                            if let CmdOutcome::Leave(next) = self.on_session_cmd(other) {
                                return next;
                            }
                        }
                    }
                }
                msg = stream.next() => {
                    let msg = match msg {
                        None => {
                            tracing::info!(connection, "feed closed by the server");
                            return Next::Backoff { auth_rejected: false };
                        }
                        Some(Err(e)) => {
                            tracing::warn!(connection, reason = %describe(&e), "feed read failed");
                            return Next::Backoff { auth_rejected: false };
                        }
                        Some(Ok(m)) => m,
                    };
                    last_frame = Instant::now();
                    let now = self.now_ms();
                    self.deps.status.frame(now);
                    let packets = match msg {
                        Message::Binary(b) => self.on_binary(&b, now),
                        Message::Text(t) => {
                            self.on_text(t.as_str(), now);
                            0
                        }
                        Message::Close(_) => {
                            tracing::info!(connection, "feed sent a close frame");
                            return Next::Backoff { auth_rejected: false };
                        }
                        _ => 0,
                    };
                    // Healthy: real market data, or open long enough. A
                    // heartbeat or a text frame alone proves nothing.
                    if !healthy && (packets > 0 || opened.elapsed() >= STABLE_AFTER) {
                        healthy = true;
                        self.attempt = 0;
                        self.deps.status.update(|s| s.reconnect_attempt = 0);
                        if reconnect {
                            self.deps.bus.publish_global(AppEvent::FeedReconnected { connection });
                        }
                    }
                }
                _ = deadline => {
                    tracing::warn!(connection, "no feed frame for 10 s; reconnecting");
                    let _ = sink.close().await;
                    return Next::Backoff { auth_rejected: false };
                }
            }
        }
    }

    /// Applies a binary frame; returns the number of market data packets read.
    fn on_binary(&mut self, frame: &[u8], now_ms: i64) -> usize {
        if parser::is_heartbeat(frame) {
            return 0;
        }
        let parsed = parser::parse_binary(frame);
        for p in &parsed.packets {
            self.deps.latest.apply(p, now_ms);
        }
        for e in parsed.errors {
            match e {
                PacketError::SkippedSegment(seg) => {
                    if self.logged_segments.insert(seg) {
                        tracing::info!(segment = seg, "currency packets are not used in Phase 1; skipping them");
                    }
                }
                PacketError::UnknownLength(len) => {
                    if self.logged_lengths.insert(len) {
                        tracing::warn!(len, "feed packet of unknown length skipped");
                    }
                }
                PacketError::Truncated { declared, available } => {
                    if !self.logged_truncated {
                        self.logged_truncated = true;
                        tracing::warn!(declared, available, "truncated feed message");
                    }
                }
            }
        }
        parsed.packets.len()
    }

    fn on_text(&mut self, text: &str, now_ms: i64) {
        match parser::parse_text(text, now_ms) {
            TextMessage::Order(frame) => {
                if let Some(db) = self.deps.db.clone() {
                    // The postback checksum is not needed and is treated as sensitive.
                    let mut payload = frame.raw.clone();
                    if let Some(obj) = payload.as_object_mut() {
                        obj.remove("checksum");
                    }
                    let row = (frame.received_at_ms, frame.order_id.clone(), frame.status.clone(), payload.to_string());
                    tokio::spawn(async move {
                        let r = db
                            .write(move |tx| {
                                tx.execute(
                                    "INSERT INTO order_frames (received_at_ms, order_id, status, payload_json) VALUES (?1, ?2, ?3, ?4)",
                                    rusqlite::params![row.0, row.1, row.2, row.3],
                                )?;
                                Ok(())
                            })
                            .await;
                        if let Err(e) = r {
                            tracing::warn!(error = %e, "could not record an order frame");
                        }
                    });
                }
                self.deps.bus.publish(Some(Mode::Live), AppEvent::OrderFrameReceived(*frame));
            }
            TextMessage::Error(text) => {
                self.deps.bus.alert(Some(Mode::Live), Severity::Warning, "The Kite feed reported an error.", Some(text));
            }
            TextMessage::Message(text) => {
                self.deps.bus.alert(Some(Mode::Live), Severity::Info, "Message from Kite.", Some(text));
            }
            TextMessage::UnreadableOrder(reason) => {
                tracing::warn!(reason = %reason, "an order frame could not be read; the orderbook is read again");
                self.deps.bus.publish(Some(Mode::Live), AppEvent::OrderFrameUnreadable { reason });
            }
            TextMessage::Other(what) => tracing::debug!(what = %what, "feed text frame ignored"),
        }
    }
}

/// A short, URL-free description of a socket error.
fn describe(e: &tungstenite::Error) -> String {
    match e {
        tungstenite::Error::Http(r) => format!("HTTP {}", r.status().as_u16()),
        tungstenite::Error::Io(io) => format!("io: {}", io.kind()),
        tungstenite::Error::Tls(_) => "tls error".into(),
        tungstenite::Error::Url(_) => "invalid url".into(),
        tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed => "closed".into(),
        tungstenite::Error::Protocol(p) => format!("protocol: {p}"),
        _ => "socket error".into(),
    }
}

async fn send_text<S>(sink: &mut S, value: serde_json::Value) -> bool
where
    S: Sink<Message> + Unpin,
{
    sink.send(Message::text(value.to_string())).await.is_ok()
}

/// Builds the subscribe and mode messages for a token set: per mode, chunks
/// of [`SUBSCRIBE_CHUNK`], each a `subscribe` followed by a `mode`.
pub fn subscribe_messages(tokens: &[(u32, MdMode)]) -> Vec<serde_json::Value> {
    let mut by_mode: BTreeMap<MdMode, Vec<u32>> = BTreeMap::new();
    for (t, m) in tokens {
        by_mode.entry(*m).or_default().push(*t);
    }
    let mut out = Vec::new();
    for (mode, mut list) in by_mode {
        list.sort_unstable();
        list.dedup();
        for chunk in list.chunks(SUBSCRIBE_CHUNK) {
            out.push(serde_json::json!({ "a": "subscribe", "v": chunk }));
            out.push(serde_json::json!({ "a": "mode", "v": [mode.kite_word(), chunk] }));
        }
    }
    out
}

/// Builds the unsubscribe messages in chunks of [`SUBSCRIBE_CHUNK`].
pub fn unsubscribe_messages(tokens: &[u32]) -> Vec<serde_json::Value> {
    tokens.chunks(SUBSCRIBE_CHUNK).map(|c| serde_json::json!({ "a": "unsubscribe", "v": c })).collect()
}

async fn send_subscribe<S>(sink: &mut S, tokens: &[(u32, MdMode)]) -> bool
where
    S: Sink<Message> + Unpin,
{
    for m in subscribe_messages(tokens) {
        if !send_text(sink, m).await {
            return false;
        }
    }
    true
}

async fn send_unsubscribe<S>(sink: &mut S, tokens: &[u32]) -> bool
where
    S: Sink<Message> + Unpin,
{
    for m in unsubscribe_messages(tokens) {
        if !send_text(sink, m).await {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::{FixedClock, SystemClock};
    use crate::kite::parser::tests::{ltp_packet, message};
    use parking_lot::Mutex;
    use tokio::net::TcpListener;
    use zeroize::Zeroizing;

    #[test]
    fn backoff_schedule() {
        assert_eq!(backoff_delay(1), Duration::from_secs(1));
        assert_eq!(backoff_delay(5), Duration::from_secs(16));
        assert_eq!(backoff_delay(6), Duration::from_secs(30));
        assert_eq!(backoff_delay(60), Duration::from_secs(30));
    }

    #[test]
    fn subscribe_messages_group_by_mode_in_chunks() {
        let mut tokens: Vec<(u32, MdMode)> = (1..=450).map(|t| (t, MdMode::Full)).collect();
        tokens.push((9_999, MdMode::Ltp));
        let msgs = subscribe_messages(&tokens);
        // ltp: 1 chunk; full: 3 chunks; each chunk is subscribe plus mode.
        assert_eq!(msgs.len(), 8);
        assert_eq!(msgs[0], serde_json::json!({ "a": "subscribe", "v": [9_999] }));
        assert_eq!(msgs[1], serde_json::json!({ "a": "mode", "v": ["ltp", [9_999]] }));
        assert_eq!(msgs[2]["v"].as_array().unwrap().len(), 200);
        assert_eq!(msgs[3]["v"][0], "full");
        assert_eq!(msgs[6]["v"].as_array().unwrap().len(), 50);
        let un = unsubscribe_messages(&(1..=201).collect::<Vec<_>>());
        assert_eq!(un.len(), 2);
        assert_eq!(un[1], serde_json::json!({ "a": "unsubscribe", "v": [201] }));
    }

    fn auth(gen: u64) -> Arc<KiteAuth> {
        Arc::new(KiteAuth { api_key: "key123".into(), access_token: Zeroizing::new("tok&en".into()), generation: gen })
    }

    #[test]
    fn url_carries_encoded_credentials() {
        let u = socket_url("wss://ws.kite.trade", &auth(1)).unwrap();
        assert_eq!(u, "wss://ws.kite.trade/?api_key=key123&access_token=tok%26en");
    }

    struct Rig {
        handle: TickerHandle,
        latest: Arc<LatestStore>,
        status: Arc<FeedStatus>,
        bus: EventBus,
        rejected: Arc<Mutex<Vec<u64>>>,
    }

    fn rig(url: String, desired: Vec<(u32, MdMode)>) -> Rig {
        rig_with_verdict(url, desired, false)
    }

    /// `session_valid` is the answer of the session check after a handshake 403.
    fn rig_with_verdict(url: String, desired: Vec<(u32, MdMode)>, session_valid: bool) -> Rig {
        let clock: SharedClock = Arc::new(SystemClock);
        let bus = EventBus::new(clock.clone());
        let latest = LatestStore::new();
        for (t, _) in &desired {
            latest.track(*t);
        }
        let status = FeedStatus::new(bus.clone());
        let rejected = Arc::new(Mutex::new(Vec::new()));
        let r2 = rejected.clone();
        let (handle, rx) = TickerHandle::channel();
        let deps = TickerDeps {
            bus: bus.clone(),
            clock,
            latest: latest.clone(),
            status: status.clone(),
            desired: Arc::new(move || desired.clone()),
            on_auth_rejected: Arc::new(move |g| {
                r2.lock().push(g);
                let (tx, rx) = tokio::sync::oneshot::channel();
                let _ = tx.send(session_valid);
                rx
            }),
            db: None,
            ws_url: url,
        };
        spawn(deps, rx);
        Rig { handle, latest, status, bus, rejected }
    }

    /// Waits, event-driven, until `f` holds: re-checks after each bus event
    /// (status changes) or LatestStore wake-up (ticks). No polling. The bus
    /// receiver and the consumer exist before the first check, and
    /// `notify_one` keeps a permit, so no change can be missed.
    async fn wait_for(r: &Rig, mut f: impl FnMut() -> bool) {
        let mut rx = r.bus.subscribe();
        let consumer = r.latest.register("test-wait", false);
        let ok = tokio::time::timeout(Duration::from_secs(8), async {
            while !f() {
                tokio::select! {
                    _ = rx.recv() => {}
                    _ = consumer.changed() => {
                        consumer.drain();
                    }
                }
            }
        })
        .await;
        assert!(ok.is_ok(), "condition not reached in time");
    }

    /// Reads text frames until a `mode` message arrives; returns all of them.
    async fn read_subscription<S>(ws: &mut tokio_tungstenite::WebSocketStream<S>) -> Vec<serde_json::Value>
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    {
        let mut got = Vec::new();
        while let Some(Ok(m)) = ws.next().await {
            if let Message::Text(t) = m {
                let v: serde_json::Value = serde_json::from_str(t.as_str()).unwrap();
                let is_mode = v["a"] == "mode";
                got.push(v);
                if is_mode {
                    break;
                }
            }
        }
        got
    }

    #[tokio::test]
    async fn resubscribes_on_every_socket_and_feeds_the_store() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        const T: u32 = 147523591;
        let server = tokio::spawn(async move {
            let mut seen = Vec::new();
            // First socket: check the subscription, send a tick and an order frame, then drop.
            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            seen.push(read_subscription(&mut ws).await);
            ws.send(Message::binary(message(&[ltp_packet(T, 512_300)]))).await.unwrap();
            let order = r#"{"type":"order","data":{"order_id":"1","status":"OPEN","tag":"RAMT00000001"}}"#;
            ws.send(Message::text(order)).await.unwrap();
            drop(ws);
            // Second socket after the 1 s backoff: the whole set again.
            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            seen.push(read_subscription(&mut ws).await);
            ws.send(Message::binary(vec![0u8])).await.unwrap();
            ws.send(Message::binary(message(&[ltp_packet(T, 512_400)]))).await.unwrap();
            // Keep it open until the test ends.
            let _ = ws.next().await;
            seen
        });

        let r = rig(format!("ws://{addr}"), vec![(T, MdMode::Full)]);
        let mut events = r.bus.subscribe();
        r.handle.send(TickerCommand::Connect { auth: auth(4) });

        wait_for(&r, || r.latest.get(T).map(|s| s.ltp_paise) == Some(512_300)).await;
        wait_for(&r, || r.latest.get(T).map(|s| s.ltp_paise) == Some(512_400)).await;
        let st = r.status.snapshot();
        assert_eq!(st.state, MdState::Live);
        assert_eq!(st.reconnect_attempt, 0);
        assert!(st.last_frame_at_ms.is_some());

        // Events: an order frame on the bus, then FeedReconnected for the second socket.
        let mut kinds = Vec::new();
        while let Ok(env) = events.try_recv() {
            kinds.push(env.kind());
            if let AppEvent::OrderFrameReceived(f) = &env.event {
                assert_eq!(f.tag.as_deref(), Some("RAMT00000001"));
                assert_eq!(env.mode, Some(Mode::Live));
            }
        }
        assert!(kinds.contains(&"OrderFrameReceived"));
        assert!(kinds.contains(&"FeedReconnected"));
        assert!(kinds.contains(&"MdStatusChanged"));

        r.handle.send(TickerCommand::Disconnect);
        wait_for(&r, || r.status.snapshot().state == MdState::Idle).await;
        let seen = server.await.unwrap();
        let expected = vec![
            serde_json::json!({ "a": "subscribe", "v": [T] }),
            serde_json::json!({ "a": "mode", "v": ["full", [T]] }),
        ];
        assert_eq!(seen, vec![expected.clone(), expected]);
    }

    /// A server that answers every handshake with HTTP 403; counts the attempts.
    async fn refusing_server() -> (String, Arc<std::sync::atomic::AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let c2 = count.clone();
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            while let Ok((mut tcp, _)) = listener.accept().await {
                c2.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 2048];
                let _ = tcp.read(&mut buf).await;
                let _ = tcp.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n").await;
                let _ = tcp.flush().await;
            }
        });
        (format!("ws://{addr}"), count)
    }

    #[tokio::test]
    async fn handshake_403_reports_the_generation() {
        let (url, _count) = refusing_server().await;
        let r = rig(url, vec![]);
        r.handle.send(TickerCommand::Connect { auth: auth(9) });
        // The session check failed: the supervisor backs off (the session actor
        // ends the session, which disconnects the feed).
        wait_for(&r, || {
            let s = r.status.snapshot();
            s.state == MdState::AuthRejected && s.reconnect_attempt == 1
        })
        .await;
        assert_eq!(r.rejected.lock()[0], 9);
        // Logout during the backoff goes idle at once.
        r.handle.send(TickerCommand::Disconnect);
        wait_for(&r, || r.status.snapshot().state == MdState::Idle).await;
    }

    #[tokio::test]
    async fn refused_feed_of_a_valid_session_stops_retrying() {
        let (url, count) = refusing_server().await;
        let r = rig_with_verdict(url, vec![], true);
        r.handle.send(TickerCommand::Connect { auth: auth(5) });
        let parked = || {
            let s = r.status.snapshot();
            s.state == MdState::AuthRejected && s.message.as_deref() == Some(FEED_REFUSED_MESSAGE)
        };
        wait_for(&r, parked).await;
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert_eq!(*r.rejected.lock(), vec![5]);
        // A triggering event tries exactly once more, then parks again.
        r.handle.send(TickerCommand::Retry);
        wait_for(&r, || r.status.snapshot().state == MdState::Connecting).await;
        wait_for(&r, parked).await;
        assert_eq!(count.load(Ordering::SeqCst), 2);
        assert_eq!(*r.rejected.lock(), vec![5, 5]);
        r.handle.send(TickerCommand::Disconnect);
        wait_for(&r, || r.status.snapshot().state == MdState::Idle).await;
    }

    #[tokio::test]
    async fn heartbeats_alone_do_not_reset_the_backoff() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            // Two sockets that each send one heartbeat, then close.
            for _ in 0..2 {
                let (tcp, _) = listener.accept().await.unwrap();
                let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
                ws.send(Message::binary(vec![0u8])).await.unwrap();
                drop(ws);
            }
            // Keep listening so the third attempt does not fail fast.
            let _keep = listener.accept().await;
            std::future::pending::<()>().await;
        });
        let r = rig(format!("ws://{addr}"), vec![]);
        let mut events = r.bus.subscribe();
        r.handle.send(TickerCommand::Connect { auth: auth(2) });
        // After two short-lived sockets the counter keeps growing (2), instead of
        // being reset to 0 by the heartbeat and starting over at 1.
        wait_for(&r, || r.status.snapshot().reconnect_attempt == 2).await;
        while let Ok(env) = events.try_recv() {
            assert_ne!(env.kind(), "FeedReconnected");
        }
        r.handle.send(TickerCommand::Disconnect);
        wait_for(&r, || r.status.snapshot().state == MdState::Idle).await;
    }

    #[tokio::test]
    async fn status_publishes_only_visible_changes() {
        let bus = EventBus::new(Arc::new(FixedClock::new(5)));
        let mut rx = bus.subscribe();
        let st = FeedStatus::new(bus.clone());
        st.update(|s| s.state = MdState::Connecting);
        st.update(|s| s.state = MdState::Connecting);
        st.frame(77);
        st.set_subscription_count(2);
        st.set_subscription_count(2);
        assert_eq!(bus.last_seq(), 2);
        let first = rx.recv().await.unwrap();
        assert_eq!(first.kind(), "MdStatusChanged");
        let snap = st.snapshot();
        assert_eq!((snap.last_frame_at_ms, snap.subscription_count), (Some(77), 2));
    }
}
