//! Kite WebSocket supervisor (owner: AGENT STREAM). Spec section 6.
//!
//! One task owns one socket `wss://ws.kite.trade?api_key=..&access_token=..`
//! (never log the URL). States: `idle`, `connecting`, `live`, `backoff`,
//! `authRejected`, published as `MdStatusChanged`.
//!
//! - Reconnect backoff after a disconnect: 1, 2, 4, 8, 16, then 30 s while the
//!   session is active; reset after the first frame following a subscribe.
//! - A read timeout of 10 s with no frame (Kite sends 1-byte heartbeats) closes
//!   and reconnects.
//! - A handshake 403 calls `SessionHandle::report_token_rejected`.
//! - On every new socket, resend the whole desired subscription set in chunks
//!   of 200 tokens with modes; publish `FeedReconnected` on the first frame of a
//!   reconnect (not the first connect).
//! - Binary frames go to `LatestStore::apply`; `order` text frames go to the bus
//!   as `OrderFrameReceived` (lossless) and to the `order_frames` table.
//!
//! The supervisor is driven by commands from `MarketDataHandle`; it never polls.

use std::time::Duration;

use tokio::sync::mpsc;

use crate::types::MdMode;

use super::KiteAuth;

/// Backoff schedule in seconds; the last value repeats.
pub const BACKOFF_SECS: [u64; 6] = [1, 2, 4, 8, 16, 30];

/// Read timeout: no frame for this long closes and reconnects.
pub const READ_TIMEOUT: Duration = Duration::from_secs(10);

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_schedule() {
        assert_eq!(backoff_delay(1), Duration::from_secs(1));
        assert_eq!(backoff_delay(5), Duration::from_secs(16));
        assert_eq!(backoff_delay(6), Duration::from_secs(30));
        assert_eq!(backoff_delay(60), Duration::from_secs(30));
    }
}
