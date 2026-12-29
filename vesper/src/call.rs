//! The media connection to the Vesper server's relay: the picture and its sound out, the player's gamepad in. It takes
//! nobody's voice or screen.

use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use str0m::change::{SdpAnswer, SdpPendingOffer};
use str0m::channel::{ChannelConfig, ChannelId, Reliability};
use str0m::format::{Codec, PayloadParams};
use str0m::media::{Direction, Frequency, MediaKind, MediaTime, Mid};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, IceConnectionState, Input, Output, Rtc};
use tokio::sync::mpsc;

/// Label of the data channel the pad comes on.
const CHANNEL: &str = "pad";
/// Constrained baseline: the one H.264 every browser offers, Firefox too. It is a label only; what the stream really is
/// stands in the stream itself, and the browsers' decoders read it there.
const PROFILE: u32 = 0x42e01f;

/// To the call.
pub enum Send {
    Answer(String),
    /// `at_ns`: CLOCK_MONOTONIC ns of the capture.
    Picture {
        at_ns: u64,
        data: Vec<u8>,
    },
    Sound {
        ts: u32,
        data: Vec<u8>,
    },
}

/// From the call.
#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    Connected,
    WantKey,
    /// The player's pad; `None`: nobody plays.
    Pad(Option<[u8; 12]>),
    /// The connection broke, for good.
    Lost,
}

/// A connection. Dropping it ends it.
pub struct Call {
    pub offer: String,
    out: mpsc::Sender<Send>,
    events: mpsc::UnboundedReceiver<Event>,
}

impl Call {
    /// Prepares the offer and starts to work. `server` says which of this machine's addresses faces the relay.
    pub fn start(server: SocketAddr) -> Result<Call, String> {
        let e = |e: std::io::Error| e.to_string();
        let any: SocketAddr = match server {
            SocketAddr::V4(_) => ([0; 4], 0).into(),
            SocketAddr::V6(_) => ([0u16; 8], 0).into(),
        };
        let probe = UdpSocket::bind(any).map_err(e)?;
        probe.connect(server).map_err(e)?;
        let socket = UdpSocket::bind((probe.local_addr().map_err(e)?.ip(), 0)).map_err(e)?;
        socket.set_nonblocking(true).map_err(e)?;
        let me = socket.local_addr().map_err(e)?;

        let mut rtc = Rtc::builder()
            .clear_codecs()
            .enable_opus(true, false)
            .enable_h264(true)
            .build(Instant::now());
        rtc.add_local_candidate(Candidate::host(me, "udp").map_err(|e| e.to_string())?);
        let mut change = rtc.sdp_api();
        // The first audio line is a voice, which a game has not.
        change.add_media(MediaKind::Audio, Direction::Inactive, None, None, None);
        let picture = change.add_media(MediaKind::Video, Direction::SendOnly, None, None, None);
        let sound = change.add_media(MediaKind::Audio, Direction::SendOnly, None, None, None);
        change.add_channel_with_config(ChannelConfig {
            label: CHANNEL.into(),
            ordered: true,
            reliability: Reliability::Reliable,
            ..Default::default()
        });
        let (offer, pending) = change.apply().ok_or("no offer")?;

        let (out, orders) = mpsc::channel(4);
        let (tx, events) = mpsc::unbounded_channel();
        let run = Run {
            rtc,
            socket: tokio::net::UdpSocket::from_std(socket).map_err(e)?,
            me,
            picture,
            sound,
            pending: Some(pending),
            channel: None,
            last_picture: 0,
            sound_clock: Clock::default(),
            events: tx.clone(),
        };
        tokio::spawn(async move {
            if let Err(e) = run.run(orders).await {
                eprintln!("brisk-vesper: the media connection ended: {e}");
            }
            let _ = tx.send(Event::Lost);
        });
        Ok(Call {
            offer: offer.to_sdp_string(),
            out,
            events,
        })
    }

    /// Waits while the connection has enough to do.
    pub async fn send(&self, s: Send) {
        let _ = self.out.send(s).await; // it ended: `Lost` says so
    }

    pub async fn event(&mut self) -> Event {
        self.events.recv().await.unwrap_or(Event::Lost)
    }
}

/// The sound's clock in ms, 32 bits and its own zero, as one that only goes forward.
#[derive(Default)]
struct Clock {
    last: Option<u32>,
    ms: u64,
}

impl Clock {
    fn at(&mut self, ts: u32) -> u64 {
        let step = self.last.map_or(0, |l| ts.wrapping_sub(l) as i32);
        // Back, or far ahead: it started again.
        self.ms += if (0..60_000).contains(&step) {
            step as u64
        } else {
            5
        };
        self.last = Some(ts);
        self.ms
    }
}

fn monotonic_ns() -> u64 {
    let t = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64
}

fn plain_h264(p: &PayloadParams) -> bool {
    let f = p.spec().format;
    p.spec().codec == Codec::H264
        && f.packetization_mode == Some(1)
        && f.profile_level_id == Some(PROFILE)
}

struct Run {
    rtc: Rtc,
    socket: tokio::net::UdpSocket,
    me: SocketAddr,
    picture: Mid,
    sound: Mid,
    pending: Option<SdpPendingOffer>,
    channel: Option<ChannelId>,
    last_picture: u64,
    sound_clock: Clock,
    /// Without a limit, so this never waits for the side that may be waiting for it. The relay limits what comes.
    events: mpsc::UnboundedSender<Event>,
}

impl Run {
    async fn run(mut self, mut orders: mpsc::Receiver<Send>) -> Result<(), String> {
        let mut buf = vec![0; 2000];
        loop {
            let due = self.poll().await?;
            tokio::select! {
                o = orders.recv() => match o {
                    Some(o) => self.order(o)?,
                    None => {
                        self.rtc.disconnect();
                        let _ = self.poll().await;
                        return Ok(());
                    }
                },
                r = self.socket.recv_from(&mut buf) => {
                    if let Ok((n, source)) = r
                        && let Ok(contents) = buf[..n].try_into()
                    {
                        let packet = Receive { proto: Protocol::Udp, source, destination: self.me, contents };
                        // A stray packet is no reason to end.
                        let _ = self.rtc.handle_input(Input::Receive(Instant::now(), packet));
                    }
                }
                _ = tokio::time::sleep_until(due.into()) => {
                    self.rtc.handle_input(Input::Timeout(Instant::now())).map_err(|e| e.to_string())?;
                }
            }
        }
    }

    fn order(&mut self, o: Send) -> Result<(), String> {
        let e = |e: str0m::RtcError| e.to_string();
        let now = Instant::now();
        match o {
            Send::Answer(sdp) => {
                let sdp = SdpAnswer::from_sdp_string(&sdp).map_err(|e| e.to_string())?;
                let pending = self.pending.take().ok_or("a second answer")?;
                self.rtc.sdp_api().accept_answer(pending, sdp).map_err(e)?;
            }
            Send::Picture { at_ns, data } => {
                let age = Duration::from_nanos(monotonic_ns().saturating_sub(at_ns));
                let captured = now.checked_sub(age).unwrap_or(now);
                // 90 kHz. Two frames never share a time, whatever the capture says.
                let ticks = ((u128::from(at_ns) * 9 / 100_000) as u64).max(self.last_picture + 1);
                self.last_picture = ticks;
                let Some(w) = self.rtc.writer(self.picture) else {
                    return Ok(());
                };
                let pt = w.payload_params().find(|p| plain_h264(p)).map(|p| p.pt());
                let pt = pt.ok_or("the relay takes no H.264: is game night on there?")?;
                let at = MediaTime::new(ticks, Frequency::NINETY_KHZ);
                w.write(pt, captured, at, data).map_err(e)?;
            }
            Send::Sound { ts, data } => {
                let ticks = self.sound_clock.at(ts) * 48;
                let Some(w) = self.rtc.writer(self.sound) else {
                    return Ok(());
                };
                let pt = w.payload_params().next().map(|p| p.pt());
                if let Some(pt) = pt {
                    let at = MediaTime::new(ticks, Frequency::FORTY_EIGHT_KHZ);
                    w.write(pt, now, at, data).map_err(e)?;
                }
            }
        }
        Ok(())
    }

    /// Sends what is due and reads events, until str0m wants to wait.
    async fn poll(&mut self) -> Result<Instant, String> {
        loop {
            match self.rtc.poll_output().map_err(|e| e.to_string())? {
                Output::Timeout(t) => {
                    let now = Instant::now();
                    if t > now {
                        return Ok(t);
                    }
                    self.rtc
                        .handle_input(Input::Timeout(now))
                        .map_err(|e| e.to_string())?;
                }
                Output::Transmit(t) => {
                    let _ = self.socket.send_to(&t.contents, t.destination).await;
                }
                Output::Event(e) => {
                    if let Some(e) = self.event(e)? {
                        let _ = self.events.send(e);
                    }
                }
            }
        }
    }

    fn event(&mut self, e: str0m::Event) -> Result<Option<Event>, String> {
        use str0m::Event as E;
        Ok(match e {
            E::Connected => Some(Event::Connected),
            E::KeyframeRequest(r) if r.mid == self.picture => Some(Event::WantKey),
            E::ChannelOpen(id, label) if label == CHANNEL => {
                self.channel = Some(id);
                None
            }
            // One byte means nobody plays; anything else that is no pad is nothing.
            E::ChannelData(d) if Some(d.id) == self.channel => match <[u8; 12]>::try_from(&*d.data)
            {
                Ok(state) => Some(Event::Pad(Some(state))),
                Err(_) if d.data.len() == 1 => Some(Event::Pad(None)),
                Err(_) => None,
            },
            // Without it nobody could take the pad back.
            E::ChannelClose(id) if Some(id) == self.channel => {
                return Err("the pad's channel closed".into());
            }
            E::IceConnectionStateChange(IceConnectionState::Disconnected) => {
                return Err("no way to the relay".into());
            }
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sounds_clock_only_goes_forward() {
        let mut c = Clock::default();
        let at: Vec<u64> = [u32::MAX - 4, 0, 5, 20, 3, 8, 500_000]
            .map(|t| c.at(t))
            .to_vec();
        assert_eq!(at, [0, 5, 10, 25, 30, 35, 40]);
    }
}
