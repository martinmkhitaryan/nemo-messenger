//! 1:1 voice and camera: webrtc-rs ICE/DTLS-SRTP with `iceTransportPolicy=relay` (ADR-0024).
//! Signaling and DTLS fingerprint binding stay in this crate; TURN is coturn.

use std::collections::VecDeque;
use std::env;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use rand::Rng;
use rtc::interceptor::{
    Attribute, CongestionControlBuilder, Interceptor, NackGeneratorBuilder, Packet, Registry, Slot,
    StreamInfo,
    TaggedPacket, TwccSenderBuilder,
};
use rtc::media::Sample;
use rtc::rtcp::payload_feedbacks::picture_loss_indication::PictureLossIndication;
use rtc::rtp;
use rtc::rtp_transceiver::rtp_sender::{
    RTCRtpCodec, RTCRtpCodecParameters, RTCRtpCodingParameters, RTCRtpEncodingParameters,
    RtpCodecKind,
};
use rtc::sansio::Protocol;
use tokio::time::{sleep, timeout, Instant};
use webrtc::media_stream::track_local::static_rtp::TrackLocalStaticRTP;
use webrtc::media_stream::track_local::static_sample::TrackLocalStaticSample;
use webrtc::media_stream::track_local::{TrackLocal, TrackLocalEvent};
use webrtc::media_stream::track_remote::{TrackRemote, TrackRemoteEvent};
use webrtc::media_stream::MediaStreamTrack;
use webrtc::peer_connection::{
    register_default_interceptors, MediaEngine, PeerConnection, PeerConnectionBuilder,
    PeerConnectionEventHandler, RTCConfigurationBuilder, RTCIceCandidateType,
    RTCIceConnectionState, RTCIceGatheringState, RTCIceServer, RTCIceTransportPolicy,
    RTCPeerConnectionIceEvent, RTCPeerConnectionState, RTCSessionDescription, SettingEngineBuilder,
};

use crate::app::{random_call_id, reject_direct_ice, CALL_ID_LEN};
use crate::audio::AudioEngine;
use crate::error::{CoreError, Result};
use crate::video::{self, CameraFrame, VideoEngine, Yuv};

const OPUS_PT: u8 = 111;
const MIME_OPUS: &str = "audio/opus";
const MIME_VP8: &str = "video/VP8";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const CONNECT_INTERVAL: Duration = Duration::from_millis(50);
/// 20 ms Opus DTX/silence TOC used so tests do not need libopus.
const OPUS_SILENCE: &[u8] = &[0xF8, 0xFF, 0xFE];

#[derive(Clone, Debug)]
pub struct TurnConfig {
    pub url: String,
    pub username: String,
    pub credential: String,
    /// Address to send from. `None` uses the one this machine reaches the relay with.
    pub bind: Option<String>,
}

impl TurnConfig {
    pub fn ice_bind() -> Option<String> {
        env::var("NEMO_ICE_BIND")
            .ok()
            .or_else(|| cfg!(target_os = "android").then(|| "0.0.0.0:0".into()))
    }

    fn ice_servers(&self) -> Vec<RTCIceServer> {
        vec![RTCIceServer {
            urls: vec![self.url.clone()],
            username: self.username.clone(),
            credential: self.credential.clone(),
            ..Default::default()
        }]
    }

    /// A loopback socket reaches only a relay on this machine, and any other
    /// socket does not reach a relay on loopback. The route to the relay decides.
    async fn local_addrs(&self) -> Result<Vec<String>> {
        if let Some(bind) = &self.bind {
            return Ok(vec![bind.clone()]);
        }
        let mut addrs = Vec::new();
        for url in self.ice_servers()[0].urls().map_err(call_err)? {
            let relays = tokio::net::lookup_host((url.host.as_str(), url.port))
                .await
                .map_err(call_err)?;
            for relay in relays {
                let Some(addr) = route_to(relay).await else {
                    continue;
                };
                let addr = SocketAddr::new(addr.ip(), 0).to_string();
                if !addrs.contains(&addr) {
                    addrs.push(addr);
                }
            }
        }
        if addrs.is_empty() {
            return Err(CoreError::Call("no route to the relay".into()));
        }
        Ok(addrs)
    }

    pub fn from_env() -> Self {
        Self {
            url: env::var("NEMO_TURN_URL").unwrap_or_else(|_| "turn:127.0.0.1:3478".into()),
            username: env::var("NEMO_TURN_USER").unwrap_or_else(|_| "nemo".into()),
            credential: env::var("NEMO_TURN_PASS").unwrap_or_else(|_| "nemo".into()),
            bind: Self::ice_bind(),
        }
    }
}

/// The local address the system sends from to reach `relay`. Sends nothing.
async fn route_to(relay: SocketAddr) -> Option<SocketAddr> {
    let any = if relay.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" };
    let socket = tokio::net::UdpSocket::bind(any).await.ok()?;
    socket.connect(relay).await.ok()?;
    socket.local_addr().ok()
}

#[derive(Clone, Debug)]
pub struct LocalSignal {
    pub call_id: [u8; CALL_ID_LEN],
    pub sdp: String,
    pub dtls_fp: String,
    pub ice: Vec<String>,
}

struct CallEvents {
    ice: std::sync::Mutex<Vec<String>>,
    forbidden: AtomicBool,
    gathering_done: AtomicBool,
    connected_done: AtomicBool,
    received: AtomicU64,
    closed: AtomicBool,
    audio: Arc<AudioEngine>,
    video: Arc<VideoEngine>,
}

#[derive(Clone)]
struct Handler {
    events: Arc<CallEvents>,
}

#[async_trait::async_trait]
impl PeerConnectionEventHandler for Handler {
    async fn on_ice_candidate(&self, event: RTCPeerConnectionIceEvent) {
        match event.candidate.typ {
            RTCIceCandidateType::Host | RTCIceCandidateType::Srflx => {
                self.events.forbidden.store(true, Ordering::SeqCst);
            }
            RTCIceCandidateType::Relay => {
                if let Ok(init) = event.candidate.to_json() {
                    if let Ok(mut ice) = self.events.ice.lock() {
                        ice.push(hide_local_addr(&init.candidate));
                    }
                }
            }
            _ => {}
        }
    }

    async fn on_ice_gathering_state_change(&self, state: RTCIceGatheringState) {
        if state == RTCIceGatheringState::Complete {
            self.events.gathering_done.store(true, Ordering::SeqCst);
        }
    }

    async fn on_ice_connection_state_change(&self, state: RTCIceConnectionState) {
        if state == RTCIceConnectionState::Connected || state == RTCIceConnectionState::Completed {
            self.events.connected_done.store(true, Ordering::SeqCst);
        }
    }

    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        if state == RTCPeerConnectionState::Connected {
            self.events.connected_done.store(true, Ordering::SeqCst);
        }
        // `Disconnected` is a pause: the connection comes back, or it turns
        // into `Failed`.
        if matches!(
            state,
            RTCPeerConnectionState::Failed | RTCPeerConnectionState::Closed
        ) {
            self.events.closed.store(true, Ordering::SeqCst);
        }
    }

    async fn on_track(&self, track: Arc<dyn TrackRemote>) {
        let events = Arc::clone(&self.events);
        if track.kind().await == RtpCodecKind::Video {
            tokio::spawn(receive_pictures(track, events));
            return;
        }
        tokio::spawn(async move {
            while let Some(ev) = track.poll().await {
                match ev {
                    TrackRemoteEvent::OnRtpPacket(pkt) => {
                        events.received.fetch_add(1, Ordering::Relaxed);
                        events
                            .audio
                            .receive(pkt.header.sequence_number, &pkt.payload);
                    }
                    TrackRemoteEvent::OnEnded => break,
                    _ => {}
                }
            }
        });
    }
}

/// Shows what the other camera sees, until the call ends.
async fn receive_pictures(track: Arc<dyn TrackRemote>, events: Arc<CallEvents>) {
    let Some(ssrc) = track.ssrcs().await.first().copied() else {
        return;
    };
    let mut assembler = video::Assembler::default();
    let mut opener = video::Opener::new();
    let mut heard = Instant::now();
    while !events.closed.load(Ordering::SeqCst) {
        // Also without a packet: one that is missing gets only so much time.
        match timeout(Duration::from_millis(50), track.poll()).await {
            Ok(Some(TrackRemoteEvent::OnRtpPacket(pkt))) => {
                heard = Instant::now();
                let header = &pkt.header;
                let now = heard.into_std();
                assembler.push(header.sequence_number, header.marker, &pkt.payload, now);
            }
            Ok(None | Some(TrackRemoteEvent::OnEnded)) => break,
            Ok(_) => {}
            Err(_) if heard.elapsed() > video::NOTHING_COMES => {
                events.video.peer.show(None);
                assembler = video::Assembler::default();
                continue;
            }
            Err(_) => {}
        }
        while let Some(data) = assembler.pop(std::time::Instant::now()) {
            if data == video::OFF {
                events.video.peer.show(None);
                continue;
            }
            // Not on the threads that the sound needs.
            let work = tokio::task::spawn_blocking(move || {
                let picture = opener.open(&data);
                (opener, picture)
            });
            let Ok((back, picture)) = work.await else {
                return;
            };
            opener = back;
            match picture {
                Ok(Some(picture)) => events.video.peer.show(Some(picture)),
                Ok(None) => {}
                Err(()) => assembler.lost(std::time::Instant::now()),
            }
        }
        if assembler.asks(std::time::Instant::now()) {
            let ask = PictureLossIndication {
                sender_ssrc: 0,
                media_ssrc: ssrc,
            };
            let _ = track.write_rtcp(vec![Box::new(ask)]).await;
        }
    }
    events.video.peer.show(None);
}

/// The library hands a packet to the relay only when it looks at its queues the next time. That
/// is when something else happens, up to 20 ms later in a call. An empty message makes it look
/// at once, and [`AppFilter`] drops it.
async fn send_now(track: &dyn TrackLocal) {
    let _ = track.write_rtcp(Vec::new()).await;
}

/// Lets through to the sender of the pictures that the other side needs a whole one. The
/// library keeps that to itself otherwise. Nothing leaves for [`send_now`].
#[derive(Default)]
struct AppFilter {
    read: VecDeque<TaggedPacket>,
    write: VecDeque<TaggedPacket>,
}

impl Protocol<TaggedPacket, TaggedPacket, ()> for AppFilter {
    type Rout = TaggedPacket;
    type Wout = TaggedPacket;
    type Eout = ();
    type Error = rtc::shared::error::Error;
    type Time = std::time::Instant;

    fn handle_read(&mut self, mut msg: TaggedPacket) -> std::result::Result<(), Self::Error> {
        if let Packet::Rtcp(packets) = &mut msg.message.packet {
            packets.retain(|packet| packet.as_any().is::<PictureLossIndication>());
            if packets.is_empty() {
                return Ok(());
            }
            msg.message.add(Attribute::DeliverToApplication);
        }
        self.read.push_back(msg);
        Ok(())
    }

    fn poll_read(&mut self) -> Option<Self::Rout> {
        self.read.pop_front()
    }

    fn handle_write(&mut self, msg: TaggedPacket) -> std::result::Result<(), Self::Error> {
        if !matches!(&msg.message.packet, Packet::Rtcp(packets) if packets.is_empty()) {
            self.write.push_back(msg);
        }
        Ok(())
    }

    fn poll_write(&mut self) -> Option<Self::Wout> {
        self.write.pop_front()
    }
}

impl Interceptor for AppFilter {
    fn bind_local_stream(&mut self, _: &StreamInfo) {}
    fn unbind_local_stream(&mut self, _: &StreamInfo) {}
    fn bind_remote_stream(&mut self, _: &StreamInfo) {}
    fn unbind_remote_stream(&mut self, _: &StreamInfo) {}
}

/// One 1:1 media session. ICE is relay-only; host/srflx candidates are refused.
pub struct Call {
    pc: Arc<dyn PeerConnection>,
    events: Arc<CallEvents>,
    track: Arc<TrackLocalStaticSample>,
    ssrc: u32,
    call_id: [u8; CALL_ID_LEN],
    local: LocalSignal,
    audio: Arc<AudioEngine>,
    video: Arc<VideoEngine>,
    /// Ours. Without one the other side cannot show pictures.
    camera: Option<(Arc<TrackLocalStaticRTP>, u32)>,
    /// The other side sends and shows pictures too.
    has_video: AtomicBool,
    ice_sent: AtomicUsize,
}

impl Call {
    pub async fn offer(turn: &TurnConfig) -> Result<Self> {
        Self::offer_with(turn, false).await
    }

    pub async fn offer_with(turn: &TurnConfig, cbr: bool) -> Result<Self> {
        let call_id = random_call_id();
        Self::create(turn, call_id, None, cbr, true).await
    }

    pub async fn answer(turn: &TurnConfig, remote: &LocalSignal) -> Result<Self> {
        Self::answer_with(turn, remote, false).await
    }

    pub async fn answer_with(turn: &TurnConfig, remote: &LocalSignal, cbr: bool) -> Result<Self> {
        let video = video::sends_video(&remote.sdp);
        Self::create(turn, remote.call_id, Some(remote), cbr, video).await
    }

    async fn create(
        turn: &TurnConfig,
        call_id: [u8; CALL_ID_LEN],
        remote: Option<&LocalSignal>,
        cbr: bool,
        with_video: bool,
    ) -> Result<Self> {
        let video = VideoEngine::new();
        let mut media_engine = MediaEngine::default();
        let (voice, picture) = (opus_codec(), vp8_codec());
        let codecs = [
            (voice.clone(), OPUS_PT, RtpCodecKind::Audio),
            (picture.clone(), video::VP8_PT, RtpCodecKind::Video),
        ];
        for (rtp_codec, payload_type, kind) in codecs {
            let codec = RTCRtpCodecParameters {
                rtp_codec,
                payload_type,
            };
            media_engine.register_codec(codec, kind).map_err(call_err)?;
        }
        // Not the library's pacer: it has one queue, and the voice would wait behind a picture.
        let registry = register_default_interceptors(Registry::new(), &mut media_engine)
            .map_err(call_err)?
            .with(
                Slot::CongestionControl,
                CongestionControlBuilder::new(video.estimator()).build(),
            )
            .with(Slot::TwccSender, TwccSenderBuilder::new().build())
            .with(
                Slot::NackGenerator,
                NackGeneratorBuilder::new()
                    .with_max_nacks_per_packet(video::ASKS)
                    .build(),
            )
            .with(Slot::from(14_000), AppFilter::default());
        let config = RTCConfigurationBuilder::new()
            .with_ice_servers(turn.ice_servers())
            .with_ice_transport_policy(RTCIceTransportPolicy::Relay)
            .build();
        // The library would wait two seconds for something better than a relay. It also
        // tries only five times a second, and stops trying after 1.4 seconds.
        let no_wait = Some(Duration::ZERO);
        let tries = CONNECT_TIMEOUT.as_millis() / CONNECT_INTERVAL.as_millis();
        let settings = SettingEngineBuilder::new()
            .with_ice_connection_attempts(Some(CONNECT_INTERVAL), Some(tries as u16))
            .with_relay_acceptance_min_wait(no_wait)
            .with_prflx_acceptance_min_wait(no_wait)
            .build();
        let audio = AudioEngine::new(cbr)?;
        let events = Arc::new(CallEvents {
            ice: std::sync::Mutex::new(Vec::new()),
            forbidden: AtomicBool::new(false),
            gathering_done: AtomicBool::new(false),
            connected_done: AtomicBool::new(false),
            received: AtomicU64::new(0),
            closed: AtomicBool::new(false),
            audio: Arc::clone(&audio),
            video: Arc::clone(&video),
        });
        let handler = Arc::new(Handler {
            events: Arc::clone(&events),
        });
        let pc = PeerConnectionBuilder::new()
            .with_configuration(config)
            .with_setting_engine(settings)
            .with_media_engine(media_engine)
            .with_interceptor_registry(registry)
            .with_handler(handler)
            .with_udp_addrs(turn.local_addrs().await?)
            .build()
            .await
            .map_err(call_err)?;
        let pc: Arc<dyn PeerConnection> = Arc::new(pc);

        let (voice, ssrc) = media_track("nemo-audio", "nemo-opus", RtpCodecKind::Audio, voice);
        let track = Arc::new(
            TrackLocalStaticSample::new(std::time::Instant::now(), voice).map_err(call_err)?,
        );
        pc.add_track(Arc::clone(&track) as Arc<dyn TrackLocal>)
            .await
            .map_err(call_err)?;
        let camera = if with_video {
            let (pictures, ssrc) =
                media_track("nemo-video", "nemo-vp8", RtpCodecKind::Video, picture);
            let pictures = Arc::new(TrackLocalStaticRTP::new(pictures));
            pc.add_track(Arc::clone(&pictures) as Arc<dyn TrackLocal>)
                .await
                .map_err(call_err)?;
            Some((pictures, ssrc))
        } else {
            None
        };

        if let Some(remote) = remote {
            verify_fingerprint(&remote.sdp, &remote.dtls_fp)?;
            pc.set_remote_description(
                RTCSessionDescription::offer(remote.sdp.clone()).map_err(call_err)?,
            )
            .await
            .map_err(call_err)?;
            add_ice(&*pc, &remote.ice).await?;
            let answer = pc.create_answer(None).await.map_err(call_err)?;
            pc.set_local_description(answer).await.map_err(call_err)?;
        } else {
            let offer = pc.create_offer(None).await.map_err(call_err)?;
            pc.set_local_description(offer).await.map_err(call_err)?;
        }

        wait_first_relay(&events, Duration::from_secs(15)).await?;
        if events.forbidden.load(Ordering::SeqCst) {
            let _ = pc.close().await;
            return Err(CoreError::DirectIceForbidden);
        }
        let ice = events
            .ice
            .lock()
            .map_err(|_| CoreError::Call("ice lock".into()))?
            .clone();
        reject_direct_ice(&ice)?;
        if ice.is_empty() {
            let _ = pc.close().await;
            return Err(CoreError::Call("no relay ICE candidates".into()));
        }
        let sdp = pc
            .local_description()
            .await
            .ok_or_else(|| CoreError::Call("missing local SDP".into()))?
            .sdp;
        let sdp = hide_local_addr(&sdp);
        let dtls_fp = fingerprint_from_sdp(&sdp)?;
        let ice_len = ice.len();
        Ok(Self {
            pc,
            events,
            track,
            ssrc,
            call_id,
            local: LocalSignal {
                call_id,
                sdp,
                dtls_fp,
                ice,
            },
            audio,
            video,
            camera,
            // Who answers knows it from the invite.
            has_video: AtomicBool::new(with_video && remote.is_some()),
            ice_sent: AtomicUsize::new(ice_len),
        })
    }

    pub fn local(&self) -> &LocalSignal {
        &self.local
    }

    pub fn call_id(&self) -> [u8; CALL_ID_LEN] {
        self.call_id
    }

    pub async fn apply_answer(&self, remote: &LocalSignal) -> Result<()> {
        if remote.call_id != self.call_id {
            return Err(CoreError::Call("call_id mismatch".into()));
        }
        verify_fingerprint(&remote.sdp, &remote.dtls_fp)?;
        self.pc
            .set_remote_description(
                RTCSessionDescription::answer(remote.sdp.clone()).map_err(call_err)?,
            )
            .await
            .map_err(call_err)?;
        let has_video = self.camera.is_some() && video::sends_video(&remote.sdp);
        self.has_video.store(has_video, Ordering::SeqCst);
        add_ice(&*self.pc, &remote.ice).await
    }

    pub async fn add_remote_ice(&self, ice: &[String]) -> Result<()> {
        add_ice(&*self.pc, ice).await
    }

    /// Relay candidates gathered after the invite/answer snapshot (`call_ice`).
    pub fn take_unsent_ice(&self) -> Result<Vec<String>> {
        if self.events.forbidden.load(Ordering::SeqCst) {
            return Err(CoreError::DirectIceForbidden);
        }
        let ice = self
            .events
            .ice
            .lock()
            .map_err(|_| CoreError::Call("ice lock".into()))?;
        let sent = self.ice_sent.load(Ordering::SeqCst);
        if ice.len() <= sent {
            return Ok(Vec::new());
        }
        let extra = ice[sent..].to_vec();
        self.ice_sent.store(ice.len(), Ordering::SeqCst);
        drop(ice);
        reject_direct_ice(&extra)?;
        Ok(extra)
    }

    pub fn ice_gathering_done(&self) -> bool {
        self.events.gathering_done.load(Ordering::SeqCst)
    }

    pub fn is_closed(&self) -> bool {
        self.events.closed.load(Ordering::SeqCst)
    }

    pub async fn wait_connected(&self) -> Result<()> {
        if self.events.closed.load(Ordering::SeqCst) {
            return Err(CoreError::Call("closed".into()));
        }
        wait_flag(
            &self.events.connected_done,
            CONNECT_TIMEOUT,
            "ICE connected",
        )
        .await
    }

    pub fn received_rtp(&self) -> u64 {
        self.events.received.load(Ordering::Relaxed)
    }

    pub async fn send_silence_frames(&self, n: usize) -> Result<()> {
        let sample = Sample {
            data: Bytes::from_static(OPUS_SILENCE),
            timestamp: std::time::Instant::now(),
            duration: Duration::from_millis(20),
            packet_timestamp: 0,
            prev_dropped_packets: 0,
            prev_padding_packets: 0,
        };
        for _ in 0..n {
            if self.events.closed.load(Ordering::SeqCst) {
                break;
            }
            self.track
                .write_sample(self.ssrc, OPUS_PT, &sample, &[])
                .await
                .map_err(call_err)?;
            send_now(&*self.track).await;
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        Ok(())
    }

    /// Drop what the microphone recorded while the call was still connecting.
    pub fn forget_capture(&self) {
        self.audio.forget_capture();
    }

    pub fn push_capture_pcm(&self, samples: &[i16], sample_rate: u32, channels: u32) {
        self.audio.push_capture(samples, sample_rate, channels);
    }

    pub fn pull_playback_pcm(&self, max_samples: u32) -> Vec<i16> {
        self.audio.pull_playback(max_samples as usize)
    }

    /// Send the next `n` frames of the microphone, each as soon as it is recorded.
    pub async fn send_capture_frames(&self, n: usize) -> Result<()> {
        for _ in 0..n {
            if self.events.closed.load(Ordering::SeqCst) {
                break;
            }
            let pcm = self.audio.next_capture_frame().await;
            let payload = match self.audio.encode_frame(&pcm) {
                Ok(bytes) if !bytes.is_empty() => Bytes::from(bytes),
                _ => Bytes::from_static(OPUS_SILENCE),
            };
            let sample = Sample {
                data: payload,
                timestamp: std::time::Instant::now(),
                duration: Duration::from_millis(20),
                packet_timestamp: 0,
                prev_dropped_packets: 0,
                prev_padding_packets: 0,
            };
            self.track
                .write_sample(self.ssrc, OPUS_PT, &sample, &[])
                .await
                .map_err(call_err)?;
            send_now(&*self.track).await;
        }
        Ok(())
    }

    /// Whether the other side can show pictures. Known once somebody has answered.
    pub fn has_video(&self) -> bool {
        self.has_video.load(Ordering::SeqCst)
    }

    pub fn set_camera(&self, on: bool) {
        let on = on && self.has_video() && !self.is_closed();
        self.video.set_camera(on);
    }

    /// Our camera is on, and the call too.
    pub fn films(&self) -> bool {
        self.video.camera_is_on() && !self.is_closed()
    }

    pub fn push_camera(&self, frame: &CameraFrame<'_>) {
        self.video.push_camera(frame);
    }

    /// Waits for a picture newer than `after`, of our camera or of theirs. Gives its number, and
    /// no picture when that camera is off. `None` if there is nothing new before `timeout`.
    pub fn wait_picture(
        &self,
        ours: bool,
        after: u64,
        timeout: Duration,
    ) -> Option<(u64, Option<Arc<Yuv>>)> {
        let side = if ours { &self.video.own } else { &self.video.peer };
        side.wait(after, timeout)
    }

    /// Send what our camera sees until the call ends.
    pub async fn send_pictures(&self) {
        let Some((track, ssrc)) = self.camera.as_ref().filter(|_| self.has_video()) else {
            return;
        };
        let start = std::time::Instant::now();
        let mut shrinker = video::Shrinker::default();
        let mut seq = rand::rng().next_u32() as u16;
        while !self.is_closed() {
            let next = tokio::select! {
                next = self.video.next() => next,
                () = self.whole_requests(track) => break,
            };
            let now = std::time::Instant::now();
            let Some(next) = next else { break };
            let data = match next {
                video::Next::Off => {
                    shrinker = video::Shrinker::default();
                    Bytes::from_static(video::OFF)
                }
                video::Next::Picture(picture) => {
                    let engine = Arc::clone(&self.video);
                    // Not on the threads that the sound needs.
                    let work = tokio::task::spawn_blocking(move || {
                        let data = shrinker.shrink(&engine, picture, now);
                        (shrinker, data)
                    });
                    let Ok((back, data)) = work.await else {
                        return;
                    };
                    shrinker = back;
                    let Some(data) = data else { continue };
                    data
                }
            };
            let time = (start.elapsed().as_secs_f64() * f64::from(video::CLOCK)) as u64 as u32;
            let pieces = video::pieces(&data);
            let last = pieces.len() - 1;
            let mut owed = Duration::ZERO;
            for (n, payload) in pieces.into_iter().enumerate() {
                owed += self.video.pace(payload.len());
                let header = rtp::header::Header {
                    version: 2,
                    marker: n == last,
                    payload_type: video::VP8_PT,
                    sequence_number: seq,
                    timestamp: time,
                    ssrc: *ssrc,
                    ..Default::default()
                };
                seq = seq.wrapping_add(1);
                let _ = track.write_rtp(rtp::Packet { header, payload }).await;
                // A few at once are fine, and sleeping is not exact.
                if n == last || n % 4 == 3 {
                    send_now(&**track).await;
                }
                if n < last && n % 4 == 3 {
                    sleep(std::mem::take(&mut owed)).await;
                }
            }
            if data == video::OFF {
                sleep(Duration::from_millis(100)).await;
            }
        }
    }

    /// Notes when the other side needs a whole picture. Ends with the call.
    async fn whole_requests(&self, track: &TrackLocalStaticRTP) {
        while !self.is_closed() {
            match track.poll().await {
                Some(TrackLocalEvent::OnRtcpPacket(_)) => self.video.want_whole(),
                Some(_) => {}
                // The track has no connection yet.
                None => sleep(Duration::from_millis(200)).await,
            }
        }
    }

    pub async fn close(&self) -> Result<()> {
        self.events.closed.store(true, Ordering::SeqCst);
        self.audio.stop();
        self.video.stop();
        self.pc.close().await.map_err(call_err)
    }
}

fn opus_codec() -> RTCRtpCodec {
    RTCRtpCodec {
        mime_type: MIME_OPUS.into(),
        clock_rate: 48_000,
        channels: 2,
        sdp_fmtp_line: "minptime=10;useinbandfec=1".into(),
        rtcp_feedback: vec![],
    }
}

fn vp8_codec() -> RTCRtpCodec {
    RTCRtpCodec {
        mime_type: MIME_VP8.into(),
        clock_rate: video::CLOCK,
        channels: 0,
        sdp_fmtp_line: String::new(),
        rtcp_feedback: vec![],
    }
}

/// A track of its own number. The library finds a track by its name, also among those of the
/// other side, so the number is part of it.
fn media_track(
    stream: &str,
    name: &str,
    kind: RtpCodecKind,
    codec: RTCRtpCodec,
) -> (MediaStreamTrack, u32) {
    let ssrc = rand::rng().next_u32();
    let encoding = RTCRtpEncodingParameters {
        rtp_coding_parameters: RTCRtpCodingParameters {
            ssrc: Some(ssrc),
            ..Default::default()
        },
        codec,
        ..Default::default()
    };
    let id = format!("{name}-{ssrc:08x}");
    let track = MediaStreamTrack::new(stream.into(), id, "nemo".into(), kind, vec![encoding]);
    (track, ssrc)
}

/// A relay candidate also names the local address it was made from. The other
/// side does not need it (RFC 8839 allows zeros), so it stays here.
fn hide_local_addr(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut prev = "";
    for piece in text.split_inclusive([' ', '\r', '\n']) {
        let word = piece.trim_end();
        match prev {
            "raddr" => {
                out.push_str(if word.contains(':') { "::" } else { "0.0.0.0" });
                out.push_str(&piece[word.len()..]);
            }
            "rport" => {
                out.push('0');
                out.push_str(&piece[word.len()..]);
            }
            _ => out.push_str(piece),
        }
        prev = word;
    }
    out
}

async fn add_ice(pc: &dyn PeerConnection, ice: &[String]) -> Result<()> {
    reject_direct_ice(ice)?;
    for candidate in ice {
        pc.add_ice_candidate(webrtc::peer_connection::RTCIceCandidateInit {
            candidate: candidate.clone(),
            ..Default::default()
        })
        .await
        .map_err(call_err)?;
    }
    Ok(())
}

async fn wait_first_relay(events: &CallEvents, timeout: Duration) -> Result<()> {
    let deadline = Instant::now() + timeout;
    loop {
        if events.forbidden.load(Ordering::SeqCst) {
            return Err(CoreError::DirectIceForbidden);
        }
        let n = events.ice.lock().map(|g| g.len()).unwrap_or(0);
        if n > 0 {
            return Ok(());
        }
        if events.gathering_done.load(Ordering::SeqCst) {
            return Err(CoreError::Call("no relay ICE candidates".into()));
        }
        if Instant::now() >= deadline {
            return Err(CoreError::Call("ICE gathering timed out".into()));
        }
        sleep(Duration::from_millis(10)).await;
    }
}

async fn wait_flag(flag: &AtomicBool, timeout: Duration, what: &str) -> Result<()> {
    let deadline = Instant::now() + timeout;
    while !flag.load(Ordering::SeqCst) {
        if Instant::now() >= deadline {
            return Err(CoreError::Call(format!("{what} timed out")));
        }
        sleep(Duration::from_millis(10)).await;
    }
    Ok(())
}

fn call_err<E: std::fmt::Display>(err: E) -> CoreError {
    CoreError::Call(err.to_string())
}

pub fn fingerprint_from_sdp(sdp: &str) -> Result<String> {
    for line in sdp.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("a=fingerprint:") {
            let fp = rest.trim();
            if !fp.is_empty() {
                return Ok(fp.to_string());
            }
        }
    }
    Err(CoreError::Call("SDP has no a=fingerprint".into()))
}

pub fn fingerprints_match(a: &str, b: &str) -> bool {
    normalize_fp(a) == normalize_fp(b)
}

fn normalize_fp(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_hexdigit())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn verify_fingerprint(sdp: &str, claimed: &str) -> Result<()> {
    let got = fingerprint_from_sdp(sdp)?;
    if !fingerprints_match(&got, claimed) {
        return Err(CoreError::DtlsFingerprintMismatch);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{encode, AppBody, AppHeader, AppMessage};
    use crate::video::tests::{film, scene};

    fn test_events() -> CallEvents {
        CallEvents {
            ice: std::sync::Mutex::new(Vec::new()),
            forbidden: AtomicBool::new(false),
            gathering_done: AtomicBool::new(false),
            connected_done: AtomicBool::new(false),
            received: AtomicU64::new(0),
            closed: AtomicBool::new(false),
            audio: AudioEngine::new(false).expect("opus"),
            video: VideoEngine::new(),
        }
    }

    #[tokio::test]
    async fn wait_first_relay_returns_when_a_candidate_arrives() {
        let events = test_events();
        events
            .ice
            .lock()
            .expect("ice")
            .push("candidate:1 1 udp 1 192.0.2.1 9 typ relay raddr 0.0.0.0 rport 0".into());
        wait_first_relay(&events, Duration::from_secs(1))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn wait_first_relay_fails_when_gathering_finishes_empty() {
        let events = test_events();
        events.gathering_done.store(true, Ordering::SeqCst);
        let err = wait_first_relay(&events, Duration::from_secs(1))
            .await
            .unwrap_err();
        assert!(matches!(err, CoreError::Call(msg) if msg.contains("no relay")));
    }

    #[test]
    fn fingerprint_normalizes_colons() {
        assert!(fingerprints_match("sha-256 AA:BB:CC", "sha-256 aabbcc"));
        assert!(!fingerprints_match("sha-256 aa", "sha-256 ab"));
    }

    #[test]
    fn signaling_rejects_host_ice() {
        let msg = AppMessage {
            header: AppHeader {
                conv_seq: 1,
                sent_at: 1,
                reply_to: None,
            },
            body: AppBody::CallInvite {
                call_id: [1; CALL_ID_LEN],
                sdp: "v=0".into(),
                dtls_fp: "sha-256 aa".into(),
                ice: vec!["candidate:1 1 udp 1 192.0.2.1 9 typ host".into()],
                expires_at: 2,
            },
        };
        assert!(matches!(encode(&msg), Err(CoreError::DirectIceForbidden)));
    }

    fn turn_at(url: &str) -> TurnConfig {
        TurnConfig {
            url: url.into(),
            username: "nemo".into(),
            credential: "nemo".into(),
            bind: None,
        }
    }

    #[tokio::test]
    async fn sends_from_the_address_that_reaches_the_relay() {
        for url in ["turn:127.0.0.1:3478", "turn:127.0.0.1:3478?transport=udp"] {
            assert_eq!(turn_at(url).local_addrs().await.unwrap(), ["127.0.0.1:0"]);
        }
        // Documentation address (RFC 5737). Without a network there is no route.
        if let Ok(addrs) = turn_at("turn:192.0.2.1:3478").local_addrs().await {
            assert_eq!(addrs.len(), 1);
            let addr: SocketAddr = addrs[0].parse().unwrap();
            assert!(!addr.ip().is_loopback() && !addr.ip().is_unspecified());
        }
        let mut fixed = turn_at("turn:192.0.2.1:3478");
        fixed.bind = Some("127.0.0.1:0".into());
        assert_eq!(fixed.local_addrs().await.unwrap(), ["127.0.0.1:0"]);
    }

    #[test]
    fn the_local_address_stays_out_of_the_signal() {
        let line = |raddr: &str, rport: &str| {
            let relay = "a=candidate:1 1 udp 9 192.0.2.7 49160 typ relay";
            format!("{relay} raddr {raddr} rport {rport}\r\na=mid:0\r\n")
        };
        assert_eq!(hide_local_addr(&line("10.1.2.3", "50123")), line("0.0.0.0", "0"));
        assert_eq!(hide_local_addr(&line("2001:db8::5", "50123")), line("::", "0"));
        let candidate = "candidate:1 1 udp 9 192.0.2.7 49160 typ relay raddr 10.1.2.3 rport 50123";
        assert!(hide_local_addr(candidate).ends_with("raddr 0.0.0.0 rport 0"));
        assert_eq!(hide_local_addr("v=0\r\ns=- 1 2\r\n"), "v=0\r\ns=- 1 2\r\n");
    }

    /// A coturn on this machine's loopback (`host`), or on an address of its own (`bridge`).
    fn docker_coturn(network: &str) -> Option<(String, String)> {
        let name = format!("nemo-turn-{network}-{}", std::process::id());
        let port = 13_478u16;
        let listen: &[&str] = if network == "host" {
            &["--listening-ip=127.0.0.1", "--relay-ip=127.0.0.1", "--external-ip=127.0.0.1"]
        } else {
            &["--listening-ip=0.0.0.0"]
        };
        let ok = std::process::Command::new("docker")
            .args(["run", "-d", "--rm", "--network", network, "--name", &name])
            .args([
                "coturn/coturn:4.6-alpine",
                "-n",
                "--log-file=stdout",
                "--listening-port",
                &port.to_string(),
                "--lt-cred-mech",
                "--user=nemo:nemo",
                "--realm=nemo.local",
                "--no-cli",
                "--no-tls",
                "--no-dtls",
                "--min-port=49152",
                "--max-port=49160",
                "--fingerprint",
                "--allow-loopback-peers",
            ])
            .args(listen)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .ok()?
            .success();
        if !ok {
            return None;
        }
        std::thread::sleep(Duration::from_secs(2));
        let host = if network == "host" {
            "127.0.0.1".into()
        } else {
            container_ip(&name)
        };
        // Docker's networks end at its virtual machine on macOS and Windows.
        if !cfg!(target_os = "linux") && !answers_stun(&host, port) {
            let _ = std::process::Command::new("docker")
                .args(["rm", "-f", &name])
                .status();
            return None;
        }
        Some((format!("turn:{host}:{port}"), name))
    }

    fn container_ip(name: &str) -> String {
        let format = "{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}";
        let out = std::process::Command::new("docker")
            .args(["inspect", "-f", format, name])
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    fn answers_stun(host: &str, port: u16) -> bool {
        let binding_request = [
            0x00, 0x01, 0x00, 0x00, 0x21, 0x12, 0xA4, 0x42, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12,
        ];
        let socket = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        socket
            .send_to(&binding_request, (host, port))
            .is_ok()
            && socket.recv(&mut [0u8; 512]).is_ok()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn relayed_audio_through_local_coturn() {
        relayed_audio("host").await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn relayed_audio_through_a_relay_on_another_address() {
        relayed_audio("bridge").await;
    }

    /// Needs a relay. Run with `NEMO_TEST_TURN=1` and the `NEMO_TURN_URL`, `NEMO_TURN_USER` and
    /// `NEMO_TURN_PASS` of one.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_call_has_pictures() {
        if env::var("NEMO_TEST_TURN").is_err() {
            eprintln!("skip relay picture test: NEMO_TEST_TURN is not set");
            return;
        }
        let turn = TurnConfig::from_env();
        packets_leave_at_once(&turn).await.unwrap();
        pictures_through(&turn).await.unwrap();
        no_pictures_for_an_older_version(&turn).await.unwrap();
    }

    async fn connected(turn: &TurnConfig, old: [bool; 2]) -> Result<[Arc<Call>; 2]> {
        let caller = Call::create(turn, random_call_id(), None, false, !old[0]).await?;
        let invite = caller.local();
        let callee = if old[1] {
            Call::create(turn, invite.call_id, Some(invite), false, false).await?
        } else {
            Call::answer(turn, invite).await?
        };
        caller.apply_answer(callee.local()).await?;
        let calls = [Arc::new(caller), Arc::new(callee)];
        for call in &calls {
            call.wait_connected().await?;
            let call = Arc::clone(call);
            tokio::spawn(async move { call.send_pictures().await });
        }
        // The keys are agreed on a moment after the connection is there.
        for [from, to] in [[0, 1], [1, 0]] {
            while calls[to].received_rtp() == 0 {
                calls[from].send_silence_frames(1).await?;
            }
        }
        Ok(calls)
    }

    async fn packets_leave_at_once(turn: &TurnConfig) -> Result<()> {
        let calls = connected(turn, [true, true]).await?;
        let mut took = Vec::new();
        for _ in 0..21 {
            sleep(Duration::from_millis(30)).await;
            let before = calls[1].received_rtp();
            let start = Instant::now();
            calls[0].send_silence_frames(1).await?;
            // That waits 20 ms after the packet. Nothing else happens in this call.
            while calls[1].received_rtp() == before && start.elapsed() < Duration::from_secs(1) {
                sleep(Duration::from_millis(1)).await;
            }
            took.push(start.elapsed());
        }
        took.sort();
        assert!(took[10] < Duration::from_millis(25), "a packet took {:?}", took[10]);
        for call in calls {
            call.close().await?;
        }
        Ok(())
    }

    /// The pictures that `to` shows while the camera of `from` is on for `count` of them.
    async fn watch(from: &Arc<Call>, to: &Arc<Call>, count: u32) -> (usize, u64) {
        let screen = Arc::clone(to);
        // It may have shown something before.
        let before = screen.wait_picture(false, 0, Duration::ZERO);
        let watching = std::thread::spawn(move || {
            let (mut shown, mut at) = (0, before.map_or(0, |(n, _)| n));
            while let Some((n, picture)) = screen.wait_picture(false, at, Duration::from_secs(2)) {
                at = n;
                let Some(picture) = picture else { break };
                assert_eq!((picture.width, picture.height), (320, 240));
                shown += 1;
            }
            (shown, at)
        });
        from.set_camera(true);
        for n in 0..count {
            from.push_camera(&film(&scene(320, 240, n)));
            sleep(Duration::from_millis(42)).await;
        }
        from.set_camera(false);
        tokio::task::spawn_blocking(move || watching.join().unwrap())
            .await
            .unwrap()
    }

    async fn pictures_through(turn: &TurnConfig) -> Result<()> {
        let calls = connected(turn, [false, false]).await?;
        assert!(calls.iter().all(|call| call.has_video()));
        sleep(Duration::from_millis(800)).await;
        for [from, to] in [[0, 1], [1, 0], [0, 1]] {
            let (shown, at) = watch(&calls[from], &calls[to], 48).await;
            // A busy computer leaves some out. That none gets lost is tested in `video`.
            assert!(shown >= 24, "{shown} of 48 pictures arrived");
            // It was turned off, and nothing comes after that.
            let more = calls[to].wait_picture(false, at, Duration::from_millis(300));
            assert!(more.is_none());
        }
        for call in calls {
            call.close().await?;
        }
        Ok(())
    }

    async fn no_pictures_for_an_older_version(turn: &TurnConfig) -> Result<()> {
        for old in [[true, false], [false, true]] {
            let calls = connected(turn, old).await?;
            assert!(calls.iter().all(|call| !call.has_video()));
            for call in &calls {
                call.set_camera(true);
                call.push_camera(&film(&scene(320, 240, 0)));
                assert!(call.wait_picture(true, 0, Duration::ZERO).is_none());
                call.send_silence_frames(10).await?;
            }
            sleep(Duration::from_millis(300)).await;
            for call in calls {
                assert!(call.received_rtp() > 0, "the voice still gets through");
                call.close().await?;
            }
        }
        Ok(())
    }

    async fn relayed_audio(network: &str) {
        let Some((url, name)) = docker_coturn(network) else {
            eprintln!("skip I9 relay test ({network}): docker/coturn unavailable");
            return;
        };
        let mut turn = turn_at(&url);
        turn.bind = TurnConfig::ice_bind();
        let result = async {
            let caller = Call::offer(&turn).await?;
            let callee = Call::answer(&turn, caller.local()).await?;
            caller.apply_answer(callee.local()).await?;
            caller.wait_connected().await?;
            callee.wait_connected().await?;
            caller.send_silence_frames(40).await?;
            callee.send_silence_frames(40).await?;
            let mut n = 0u64;
            for _ in 0..50 {
                n = caller.received_rtp() + callee.received_rtp();
                if n > 0 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
            let _ = caller.close().await;
            let _ = callee.close().await;
            if n == 0 {
                return Err(CoreError::Call("no RTP through TURN".into()));
            }
            pictures_through(&turn).await
        }
        .await;
        let _ = std::process::Command::new("docker")
            .args(["rm", "-f", &name])
            .status();
        result.unwrap();
    }
}
