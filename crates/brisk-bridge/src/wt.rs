//! WebTransport over HTTP/3 on quinn, server side: the subset Chrome needs to open one session
//! and receive server-initiated unidirectional streams (draft-ietf-webtrans-http3; framing from
//! `web-transport-proto`).
//!
//! Per connection: we open our control stream with SETTINGS (WebTransport, extended CONNECT,
//! datagrams), accept the browser's CONNECT on its first bidirectional stream and answer 200 only
//! when the path is the session token. The browser's own uni streams (H3 control, QPACK) are kept
//! open and ignored; its WebTransport uni streams are short messages for the bridge. Its
//! datagrams are mic audio (see `mic`).

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use subtle::ConstantTimeEq;
use tokio::io::AsyncReadExt;
use tokio::sync::{Mutex, Semaphore, mpsc};
use web_transport_proto::{ConnectRequest, ConnectResponse, Settings, StreamUni, VarInt};

use crate::path::{Heard, Meter, MeterFactory};
use crate::quic_crypto::{ServerCrypto, endpoint_config, server_config};

/// The ALPN protocol WebTransport runs on.
pub const ALPN: &[u8] = b"h3";
/// Largest browser-to-bridge message (a uni stream); longer ones are dropped.
pub const MAX_MSG: usize = 64;
/// Messages queued from the browser before new ones are dropped.
const INBOX: usize = 16;
/// Uni streams kept open ahead of their frames: enough for a few give-ups in a row before the
/// browser hears of new ones.
const SPARE: usize = 16;
/// Outgoing datagram (audio) bytes quinn may queue per connection, counting its 32 bytes of
/// overhead per datagram: about 11 packets of Sunshine's 512 kbit/s stereo (55 ms). A send into
/// a full buffer evicts the oldest queued datagrams (quinn's `send_datagram`).
pub const AUDIO_SEND_BUFFER: usize = 4096;

/// Why a WebTransport session failed or was refused.
#[derive(Debug)]
pub enum Error {
    /// The QUIC connection failed or closed.
    Connection(quinn::ConnectionError),
    /// A write to a stream failed.
    Write(quinn::WriteError),
    /// The CONNECT request was missing, malformed or not for our token.
    Refused(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Connection(e) => write!(f, "webtransport: {e}"),
            Error::Write(e) => write!(f, "webtransport: {e}"),
            Error::Refused(s) => write!(f, "webtransport refused: {s}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<quinn::ConnectionError> for Error {
    fn from(e: quinn::ConnectionError) -> Self {
        Error::Connection(e)
    }
}
impl From<quinn::WriteError> for Error {
    fn from(e: quinn::WriteError) -> Self {
        Error::Write(e)
    }
}

/// Closes every connection on `ep` with an application close and waits briefly for it to be sent,
/// so the browser learns at once that the stream is over instead of at its idle timeout.
pub async fn shut_down(ep: &quinn::Endpoint) {
    ep.close(STOPPING.into(), b"bridge stopping");
    let _ = tokio::time::timeout(CLOSE_WAIT, ep.wait_idle()).await;
}

/// A QUIC endpoint for WebTransport on `addr` (refuses the unspecified address: bind a
/// Tailscale or loopback IP).
pub fn endpoint(
    addr: SocketAddr,
    certs: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
) -> std::io::Result<quinn::Endpoint> {
    if addr.ip().is_unspecified() {
        return Err(std::io::Error::other(
            "refusing to listen on all interfaces: give a Tailscale or loopback IP",
        ));
    }
    let crypto = ServerCrypto::new(certs, key, &[ALPN]).map_err(std::io::Error::other)?;
    let mut t = quinn::TransportConfig::default();
    t.keep_alive_interval(Some(Duration::from_secs(1)));
    t.datagram_send_buffer_size(AUDIO_SEND_BUFFER);
    t.congestion_controller_factory(Arc::new(MeterFactory));
    t.max_idle_timeout(Some(
        quinn::IdleTimeout::try_from(Duration::from_secs(10)).expect("10 s fits"),
    ));
    let socket = std::net::UdpSocket::bind(addr)?;
    quinn::Endpoint::new(
        endpoint_config(),
        Some(server_config(crypto, t)),
        socket,
        Arc::new(quinn::TokioRuntime),
    )
}

/// Unauthenticated handshakes allowed at once; more are refused.
pub const MAX_PENDING: usize = 8;
/// Open connections allowed (pending handshakes, the viewer, one being replaced); more are
/// refused.
pub const MAX_CONNECTIONS: usize = MAX_PENDING + 2;
/// Application close code for a refused connection (H3_GENERAL_PROTOCOL_ERROR).
const REFUSED: u32 = 0x101;
/// Application error code of the close sent to the viewer when the bridge stops.
pub const STOPPING: u32 = 0x102;
/// How long [`shut_down`] waits for the close to go out.
const CLOSE_WAIT: Duration = Duration::from_secs(1);

/// Admits new connections and runs their handshakes: at most [`MAX_PENDING`] at a time, each
/// closed unless it opens a session for our token within `wait`.
pub struct Acceptor {
    token: Arc<str>,
    wait: Duration,
    pending: Arc<Semaphore>,
}

impl Acceptor {
    /// An acceptor that admits clients presenting `token`, waiting up to `wait` for each CONNECT.
    pub fn new(token: &str, wait: Duration) -> Self {
        Self {
            token: token.into(),
            wait,
            pending: Arc::new(Semaphore::new(MAX_PENDING)),
        }
    }

    /// The handshake to run (spawn it), or `None` when the connection was refused because
    /// [`MAX_PENDING`] handshakes are running or [`MAX_CONNECTIONS`] are open.
    pub fn admit(
        &self,
        ep: &quinn::Endpoint,
        i: quinn::Incoming,
    ) -> Option<
        impl std::future::Future<Output = Result<(Session, mpsc::Receiver<Bytes>), Error>>
        + Send
        + 'static
        + use<>,
    > {
        let permit = match self.pending.clone().try_acquire_owned() {
            Ok(p) if ep.open_connections() < MAX_CONNECTIONS => p,
            _ => {
                i.refuse();
                return None;
            }
        };
        let (token, wait) = (self.token.clone(), self.wait);
        Some(async move {
            let _permit = permit;
            let deadline = tokio::time::Instant::now() + wait;
            // A QUIC handshake that times out is dropped, which closes it (no other handle).
            let conn = tokio::time::timeout_at(deadline, i)
                .await
                .map_err(|_| Error::Refused("no QUIC handshake in time".into()))??;
            let r = match tokio::time::timeout_at(deadline, handshake(&conn, &token)).await {
                Ok(r) => r,
                Err(_) => Err(Error::Refused(format!(
                    "no WebTransport session within {} ms",
                    wait.as_millis()
                ))),
            };
            if r.is_err() {
                conn.close(REFUSED.into(), b"refused");
            }
            r
        })
    }
}

/// One WebTransport session (one browser tab).
pub struct Session {
    conn: quinn::Connection,
    /// Uni streams opened ahead of their frame, oldest first (see [`keep_spare`]).
    spare: Mutex<mpsc::Receiver<quinn::SendStream>>,
    /// Quarter stream id (session id / 4, RFC 9297): first in every datagram.
    datagram_header: Vec<u8>,
    // Closing either of these ends the session or the HTTP/3 connection.
    _control: quinn::SendStream,
    _connect: (quinn::SendStream, quinn::RecvStream),
}

/// HTTP/3 + WebTransport handshake; only a CONNECT to `/<token>` succeeds. Also returns the
/// browser's messages (the payload of each of its uni streams, at most [`MAX_MSG`] bytes). The
/// caller closes the connection on error.
async fn handshake(
    conn: &quinn::Connection,
    token: &str,
) -> Result<(Session, mpsc::Receiver<Bytes>), Error> {
    let mut control = conn.open_uni().await?;
    let mut settings = Settings::default();
    settings.enable_webtransport(1);
    settings
        .write(&mut control)
        .await
        .map_err(|e| Error::Refused(format!("settings: {e}")))?;

    let (mut send, mut recv) = conn.accept_bi().await?;
    let req = ConnectRequest::read(&mut recv)
        .await
        .map_err(|e| Error::Refused(format!("CONNECT: {e}")))?;
    let want = format!("/{token}");
    if !bool::from(req.url.path().as_bytes().ct_eq(want.as_bytes())) {
        let _ = ConnectResponse::new(http::StatusCode::NOT_FOUND)
            .write(&mut send)
            .await;
        let _ = send.finish();
        return Err(Error::Refused("wrong session token".into()));
    }
    ConnectResponse::new(http::StatusCode::OK)
        .write(&mut send)
        .await
        .map_err(|e| Error::Refused(format!("CONNECT reply: {e}")))?;
    // Only now: an unauthenticated peer gets no stream-draining tasks.
    let (tx, inbox) = mpsc::channel(INBOX);
    tokio::spawn(browser_uni_streams(conn.clone(), tx));

    let session_id = VarInt::try_from(u64::from(quinn::VarInt::from(send.id())))
        .expect("a QUIC stream id is a varint");
    let mut h = Vec::new();
    StreamUni::WEBTRANSPORT.encode(&mut h);
    session_id.encode(&mut h);
    let (spare_tx, spare) = mpsc::channel(SPARE);
    tokio::spawn(keep_spare(conn.clone(), h.into(), spare_tx));
    let s = Session {
        conn: conn.clone(),
        spare: Mutex::new(spare),
        datagram_header: datagram_header(session_id.into_inner()),
        _control: control,
        _connect: (send, recv),
    };
    Ok((s, inbox))
}

/// Opens uni streams ahead of time and sends their WebTransport header, `0x54, session id`, so the
/// browser knows a stream before its frame is written.
///
/// Chromium (158 and 159 measured) never gives back the flow control of a stream that was reset
/// before it heard of it: the whole size of the frame stays counted against the connection's
/// 15 MiB. The bridge resets frames whenever the link stalls, so after some 230 of them the
/// browser allowed no more stream data at all. Then the picture stood still for good while the
/// sound, which goes in datagrams, went on.
async fn keep_spare(conn: quinn::Connection, header: Bytes, tx: mpsc::Sender<quinn::SendStream>) {
    while let Ok(mut s) = conn.open_uni().await {
        // Above every frame: these few bytes go out first.
        let _ = s.set_priority(i32::MAX);
        if s.write_all(&header).await.is_err() || tx.send(s).await.is_err() {
            return;
        }
    }
}

/// HTTP datagram prefix for the session on CONNECT stream `stream_id`: the quarter stream id
/// (`stream_id / 4`, RFC 9297 section 2.1) as a varint.
fn datagram_header(stream_id: u64) -> Vec<u8> {
    let mut h = Vec::new();
    VarInt::try_from(stream_id / 4)
        .expect("a stream id / 4 fits a varint")
        .encode(&mut h);
    h
}

/// `d` without the prefix `h`, or `None` if `d` does not start with it.
fn strip_header<'a>(h: &[u8], d: &'a [u8]) -> Option<&'a [u8]> {
    d.strip_prefix(h)
}

/// Takes the browser's uni streams. Each gets its own task: the HTTP/3 control and QPACK
/// streams may stay silent for a long time and must not block the WebTransport ones behind them.
/// quinn caps them at 100 concurrent streams.
async fn browser_uni_streams(conn: quinn::Connection, tx: mpsc::Sender<Bytes>) {
    while let Ok(s) = conn.accept_uni().await {
        tokio::spawn(browser_uni(s, tx.clone()));
    }
}

/// A WebTransport message to forward, or an HTTP/3 stream (control, QPACK), drained until it
/// ends: stopping it would be a connection error.
async fn browser_uni(mut s: quinn::RecvStream, tx: mpsc::Sender<Bytes>) -> Option<()> {
    let typ = VarInt::read(&mut s).await.ok()?;
    if StreamUni(typ) != StreamUni::WEBTRANSPORT {
        tokio::io::copy(&mut s, &mut tokio::io::sink()).await.ok()?;
        return Some(());
    }
    VarInt::read(&mut s).await.ok()?; // session id: a connection has one session
    let mut m = Vec::with_capacity(MAX_MSG);
    (&mut s)
        .take(MAX_MSG as u64 + 1)
        .read_to_end(&mut m)
        .await
        .ok()?;
    if m.len() <= MAX_MSG {
        let _ = tx.try_send(m.into()); // full inbox: drop
    }
    Some(())
}

/// Signal value that opens a WebTransport bidirectional stream (`WT_STREAM`).
const BIDI_WEBTRANSPORT: u64 = 0x41;

/// Reads a browser bidi stream's header: true for a WebTransport stream (`0x41`, session id).
/// A connection has one session, so the id is not checked.
pub async fn is_webtransport_bi(s: &mut quinn::RecvStream) -> bool {
    matches!(VarInt::read(&mut *s).await, Ok(t) if t.into_inner() == BIDI_WEBTRANSPORT)
        && VarInt::read(&mut *s).await.is_ok()
}

impl Session {
    /// A uni stream with send priority `priority` (higher goes first) and the WebTransport header
    /// already sent. Streams come in the order they were opened.
    pub async fn open_uni(&self, priority: i32) -> Result<quinn::SendStream, Error> {
        match self.spare.lock().await.recv().await {
            Some(s) => {
                let _ = s.set_priority(priority);
                Ok(s)
            }
            // `keep_spare` stops only with the connection.
            None => Err(self.conn.closed().await.into()),
        }
    }

    /// Queues one WebTransport datagram. `Ok(true)`: the send buffer was full, so quinn evicted the
    /// oldest queued datagram(s) to make room.
    pub fn send_datagram(&self, payload: &[u8]) -> Result<bool, quinn::SendDatagramError> {
        let mut d = Vec::with_capacity(self.datagram_header.len() + payload.len());
        d.extend_from_slice(&self.datagram_header);
        d.extend_from_slice(payload);
        // Same rule as quinn's make_space_for: payload + 32 bytes of overhead must fit.
        let evict = self.conn.datagram_send_buffer_space() < d.len();
        self.conn.send_datagram(d.into())?;
        Ok(evict)
    }

    /// The next datagram from the browser for this session, without its prefix. Datagrams for
    /// other sessions are skipped. Errors when the connection ends.
    pub async fn read_datagram(&self) -> Result<Bytes, quinn::ConnectionError> {
        loop {
            let d = self.conn.read_datagram().await?;
            if let Some(p) = strip_header(&self.datagram_header, &d) {
                return Ok(d.slice_ref(p));
            }
        }
    }

    /// Largest datagram payload the connection takes now (path MTU and the browser's limit).
    pub fn max_datagram_payload(&self) -> Option<usize> {
        self.conn
            .max_datagram_size()
            .map(|m| m.saturating_sub(self.datagram_header.len()))
    }

    /// The browser's next bidirectional stream (the page's input stream); check its header with
    /// [`is_webtransport_bi`].
    pub async fn accept_bi(&self) -> Result<(quinn::SendStream, quinn::RecvStream), Error> {
        Ok(self.conn.accept_bi().await?)
    }

    /// Resolves when the browser closes the session or the connection dies.
    pub async fn closed(&self) -> quinn::ConnectionError {
        self.conn.closed().await
    }

    /// The shortest round trip measured on the current path.
    pub fn min_rtt(&self) -> Duration {
        self.conn.stats().path.min_rtt
    }

    /// What the packets acknowledged since the last call say about the path.
    pub fn heard(&self, now: u64) -> Option<Heard> {
        Meter::take(&self.conn, now)
    }

    /// Times this connection had video to send and the browser's limit on stream data did not let
    /// it. The limit is far above what a healthy stream needs, so this stays 0.
    pub fn data_blocked(&self) -> u64 {
        self.conn.stats().frame_tx.data_blocked
    }

    /// The client's address.
    pub fn remote(&self) -> SocketAddr {
        self.conn.remote_address()
    }

    /// Closes the connection with a "replaced" reason.
    pub fn close(&self) {
        self.conn.close(0u32.into(), b"replaced");
    }
}

#[cfg(test)]
mod tests {
    use super::{datagram_header, strip_header};

    #[test]
    fn strip_header_checks_the_prefix() {
        assert_eq!(strip_header(&[0x01], &[0x01, 9, 9]), Some(&[9, 9][..]));
        assert_eq!(strip_header(&[0x01], &[0x02, 9]), None);
        assert_eq!(strip_header(&[0x40, 0x40], &[0x40]), None);
    }

    #[test]
    fn datagram_header_is_the_quarter_stream_id_varint() {
        assert_eq!(datagram_header(0), [0x00]);
        assert_eq!(datagram_header(4), [0x01]);
        assert_eq!(datagram_header(8), [0x02]);
        assert_eq!(
            datagram_header(252),
            [0x3f],
            "quarter id 63: the last 1-byte varint"
        );
        assert_eq!(datagram_header(256), [0x40, 0x40], "quarter id 64: 2 bytes");
    }
}
