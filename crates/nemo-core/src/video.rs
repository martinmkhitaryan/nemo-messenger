//! The camera pictures of a 1:1 call: VP8 (RFC 6386) in RTP (RFC 7741), ADR-0038.
//!
//! The shells hand over what the camera sees and get pictures back to draw. What is in
//! between stays here: size, rate, packets, and what to do about the lost ones.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use bytes::{BufMut, Bytes, BytesMut};
use rtc::interceptor::{BandwidthEstimator, PacketReport};
use rtc::rtp::codec::vp8::Vp8Packet;
use rtc::rtp::packetizer::Depacketizer;
use tokio::sync::Notify;
use vp8_encoder::{scale_i420, EncodedFrame, Encoder, EncoderConfig, Picture};

pub(crate) const VP8_PT: u8 = 96;
pub(crate) const CLOCK: u32 = 90_000;

/// The longer side of a picture.
const MAX_SIDE: u32 = 640;
/// The other side decides what it sends. More than this is refused.
const MAX_PIXELS: u64 = 1280 * 1280;

const START_RATE: f64 = 300_000.0;
const MIN_RATE: f64 = 120_000.0;
const MAX_RATE: f64 = 1_300_000.0;
const SECOND: Duration = Duration::from_secs(1);
/// Packets that wait this long in a queue, in seconds, are too many. With the second there is room
/// for more.
const LONG_QUEUE: f64 = 0.1;
const SHORT_QUEUE: f64 = 0.05;
const MUCH_LOST: f64 = 0.1;
const LITTLE_LOST: f64 = 0.03;
const CHANGE_DOWN: Duration = Duration::from_millis(400);
const CHANGE_UP: Duration = Duration::from_millis(200);
const SHORTEST_FOR: Duration = Duration::from_secs(10);
/// What the voice needs of it, with its packet headers.
const VOICE_RATE: f64 = 50_000.0;
/// Below the first, pictures have half the width and height until there is the second again.
const SMALL_BELOW: u32 = 180_000;
const LARGE_FROM: u32 = 320_000;

/// How much of a picture goes into one packet. The relay and the encryption add to it.
pub(crate) const MAX_PIECE: usize = 1_100;
/// A lost packet is asked for every 100 ms, but not for ever: on a line that is full already,
/// everything that is sent again makes it worse.
pub(crate) const ASKS: u16 = 2;
/// After this long the picture is given up.
const GIVE_UP: Duration = Duration::from_millis(350);
const ASK_AGAIN: Duration = Duration::from_millis(500);
/// Pieces that are kept while one before them is missing.
const MAX_WAITING: i64 = 512;
/// Without any packet for this long the picture is taken down.
pub(crate) const NOTHING_COMES: Duration = Duration::from_secs(3);

/// Says that the camera is off now. No picture looks like this: it would be one without content.
pub(crate) const OFF: &[u8] = &[0; 3];
/// The word can get lost, so it is said more than once.
const SAY_OFF: u8 = 5;
/// The first packets of a call open the way for the pictures and are lost on it. Better these.
const OPEN_THE_WAY: u8 = 10;

/// What a camera gives: brightness, and two planes of colour with half the width and height.
/// The values use the full range from 0 to 255.
pub struct CameraFrame<'a> {
    pub width: u32,
    pub height: u32,
    pub y: &'a [u8],
    pub u: &'a [u8],
    pub v: &'a [u8],
    /// Bytes from one row to the next.
    pub y_stride: usize,
    pub uv_stride: usize,
    /// Bytes from one colour value to the next: 2 where both colours share a plane.
    pub uv_step: usize,
    /// Degrees to turn it clockwise, so that up is up.
    pub turn: u32,
}

/// A picture that stands upright, its three planes one after the other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Yuv {
    pub width: u32,
    pub height: u32,
    data: Vec<u8>,
}

impl Yuv {
    fn picture(&self) -> Picture<'_> {
        Picture::from_i420(&self.data, self.width, self.height).expect("the planes fit the size")
    }

    fn scaled(&self, width: u32, height: u32) -> Yuv {
        let mut data = Vec::new();
        scale_i420(&self.picture(), width, height, &mut data);
        Yuv { width, height, data }
    }

    /// Four bytes for every pixel: red, green, blue and 255.
    pub fn to_rgba(&self) -> Vec<u8> {
        let (w, h) = (self.width as usize, self.height as usize);
        let p = self.picture();
        let mut out = vec![255u8; w * h * 4];
        for (row, line) in out.chunks_exact_mut(w * 4).enumerate() {
            let y = &p.y[row * p.y_stride..][..w];
            let u = &p.u[row / 2 * p.uv_stride..][..w.div_ceil(2)];
            let v = &p.v[row / 2 * p.uv_stride..][..w.div_ceil(2)];
            for (x, pixel) in line.chunks_exact_mut(4).enumerate() {
                let light = (i32::from(y[x]) << 16) + (1 << 15);
                let (u, v) = (i32::from(u[x / 2]) - 128, i32::from(v[x / 2]) - 128);
                let part = |value: i32| (value >> 16).clamp(0, 255) as u8;
                pixel[0] = part(light + 91_881 * v);
                pixel[1] = part(light - 22_554 * u - 46_802 * v);
                pixel[2] = part(light + 116_130 * u);
            }
        }
        out
    }
}

impl CameraFrame<'_> {
    /// Upright and no larger than it is sent. `None` if the planes are shorter than they should be.
    pub fn upright(&self) -> Option<Yuv> {
        // Colour has half the size, so the last column of an odd number is left out.
        let (w, h) = (self.width as usize & !1, self.height as usize & !1);
        let end = |stride: usize, step: usize, w: usize, h: usize| {
            stride.checked_mul(h - 1)?.checked_add(step.checked_mul(w - 1)?)
        };
        let small = u64::from(self.width) * u64::from(self.height) <= 16 * MAX_PIXELS;
        if w == 0 || h == 0 || !small || self.uv_step == 0 {
            return None;
        }
        let colour = end(self.uv_stride, self.uv_step, w / 2, h / 2)?;
        if self.y.len() <= end(self.y_stride, 1, w, h)?
            || self.u.len() <= colour
            || self.v.len() <= colour
        {
            return None;
        }
        let mut data = Vec::with_capacity(w * h * 3 / 2);
        turned(&mut data, self.y, self.y_stride, 1, (w, h), self.turn);
        for plane in [self.u, self.v] {
            turned(&mut data, plane, self.uv_stride, self.uv_step, (w / 2, h / 2), self.turn);
        }
        let (width, height) = if self.turn % 180 == 0 { (w, h) } else { (h, w) };
        let upright = Yuv { width: width as u32, height: height as u32, data };
        let long = upright.width.max(upright.height);
        if long <= MAX_SIDE {
            return Some(upright);
        }
        let fit = |side: u32| ((side * MAX_SIDE / long) & !1).max(2);
        Some(upright.scaled(fit(upright.width), fit(upright.height)))
    }
}

/// Adds a plane to `out`, turned clockwise by `turn` degrees.
fn turned(
    out: &mut Vec<u8>,
    from: &[u8],
    stride: usize,
    step: usize,
    (w, h): (usize, usize),
    turn: u32,
) {
    let at = |x: usize, y: usize| from[y * stride + x * step];
    match turn % 360 {
        90 => (0..w).for_each(|x| out.extend((0..h).rev().map(|y| at(x, y)))),
        180 => (0..h).rev().for_each(|y| out.extend((0..w).rev().map(|x| at(x, y)))),
        270 => (0..w).rev().for_each(|x| out.extend((0..h).map(|y| at(x, y)))),
        _ if step == 1 => (0..h).for_each(|y| out.extend_from_slice(&from[y * stride..][..w])),
        _ => (0..h).for_each(|y| out.extend((0..w).map(|x| at(x, y)))),
    }
}

/// How much the way to the other side can take, in bits per second.
pub(crate) struct Network {
    rate: AtomicU64,
    restart: AtomicBool,
}

impl Network {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            rate: AtomicU64::new(START_RATE.to_bits()),
            restart: AtomicBool::new(false),
        })
    }

    /// What is left for pictures next to the voice.
    fn for_pictures(&self) -> u32 {
        let all = f64::from_bits(self.rate.load(Ordering::Relaxed));
        (all - VOICE_RATE) as u32
    }
}

/// Finds the rate that the way to the other side can take. Every packet that arrived is reported
/// with its time. When they need longer and longer, a queue has built up somewhere, and the voice
/// waits in it too. The library's own control notices only what gets lost.
pub(crate) struct Estimator {
    network: Arc<Network>,
    target: f64,
    /// What arrived in the last second, in bytes.
    arrived: VecDeque<(Instant, usize)>,
    /// The shortest time a packet took, now and in the ten seconds before. The other side has
    /// another clock, so only the difference between two of them says something.
    shortest: [f64; 2],
    shortest_since: Option<Instant>,
    epoch: Option<Instant>,
    queue: f64,
    loss: f64,
    changed: Option<Instant>,
}

impl Estimator {
    fn start(network: Arc<Network>) -> Self {
        Self {
            network,
            target: START_RATE,
            arrived: VecDeque::new(),
            shortest: [f64::INFINITY; 2],
            shortest_since: None,
            epoch: None,
            queue: 0.0,
            loss: 0.0,
            changed: None,
        }
    }

    /// Bits per second over the last second.
    fn received(&mut self, now: Instant) -> f64 {
        while self.arrived.front().is_some_and(|(at, _)| now - *at > SECOND) {
            self.arrived.pop_front();
        }
        self.arrived.iter().map(|(_, bytes)| *bytes as f64 * 8.0).sum()
    }

    /// How much longer than the shortest time these packets took, in seconds.
    fn measure(&mut self, now: Instant, reports: &[PacketReport]) {
        let epoch = *self.epoch.get_or_insert(now);
        if self.shortest_since.is_none_or(|since| now - since > SHORTEST_FOR) {
            self.shortest = [f64::INFINITY, self.shortest[0]];
            self.shortest_since = Some(now);
        }
        let (mut sum, mut count) = (0.0, 0);
        for report in reports {
            let Some(arrival) = report.arrival.filter(|_| report.arrived) else {
                continue;
            };
            self.arrived.push_back((now, report.size));
            // A packet can have left before the first report came.
            let left = (report.departure + SECOND).saturating_duration_since(epoch);
            let took = arrival.as_secs_f64() - left.as_secs_f64();
            self.shortest[0] = self.shortest[0].min(took);
            sum += took;
            count += 1;
        }
        if count > 0 {
            self.queue = sum / f64::from(count) - self.shortest[0].min(self.shortest[1]);
        }
        let lost = reports.iter().filter(|report| !report.arrived).count();
        self.loss = self.loss * 0.7 + lost as f64 / reports.len() as f64 * 0.3;
    }
}

impl BandwidthEstimator for Estimator {
    fn on_reports(&mut self, now: Instant, reports: &[PacketReport]) {
        if reports.is_empty() {
            return;
        }
        // Nothing but the voice says little about the way, so it starts again with the camera.
        if self.network.restart.swap(false, Ordering::Relaxed) {
            self.target = START_RATE;
            self.changed = None;
        }
        self.measure(now, reports);
        let received = self.received(now);
        let since = self.changed.map_or(SECOND, |changed| now - changed);
        // After less, the last change is not yet in what is reported.
        if self.queue > LONG_QUEUE && since >= CHANGE_DOWN {
            self.target = self.target.min(received) * 0.85;
            self.changed = Some(now);
        } else if self.loss > MUCH_LOST && since >= CHANGE_DOWN {
            self.target *= 1.0 - 0.5 * self.loss;
            self.changed = Some(now);
        } else if self.queue < SHORT_QUEUE && self.loss < LITTLE_LOST && since >= CHANGE_UP {
            // No further than what was tried: a quiet picture needs little and proves nothing.
            self.target = self.target.max((self.target * 1.05).min(received * 1.5));
            self.changed = Some(now);
        }
        self.target = self.target.clamp(MIN_RATE, MAX_RATE);
        self.network.rate.store(self.target.to_bits(), Ordering::Relaxed);
    }

    fn target_bitrate(&self) -> f64 {
        self.target
    }
}

/// The newest picture of one side, for whoever draws it.
#[derive(Default)]
pub(crate) struct Screen {
    shown: Mutex<(u64, Option<Arc<Yuv>>)>,
    changed: Condvar,
}

impl Screen {
    pub(crate) fn show(&self, picture: Option<Yuv>) {
        let mut shown = self.shown.lock().expect("screen");
        if picture.is_some() || shown.1.is_some() {
            *shown = (shown.0 + 1, picture.map(Arc::new));
            self.changed.notify_all();
        }
    }

    /// Waits for something newer than `after`: its number, and the picture if the camera is on.
    pub(crate) fn wait(&self, after: u64, timeout: Duration) -> Option<(u64, Option<Arc<Yuv>>)> {
        let shown = self.shown.lock().expect("screen");
        let (shown, late) = self
            .changed
            .wait_timeout_while(shown, timeout, |shown| shown.0 == after)
            .expect("screen");
        (!late.timed_out()).then(|| shown.clone())
    }
}

#[derive(Default)]
struct Camera {
    on: bool,
    /// The last one that is not on its way yet. An older one is not worth sending.
    picture: Option<Yuv>,
    say_off: u8,
    /// The call is over.
    end: bool,
}

pub(crate) enum Next {
    Picture(Yuv),
    Off,
}

pub struct VideoEngine {
    camera: Mutex<Camera>,
    fresh: Notify,
    pub(crate) own: Screen,
    pub(crate) peer: Screen,
    pub(crate) network: Arc<Network>,
    /// The other side cannot go on without a picture that stands alone.
    whole_wanted: AtomicBool,
}

impl VideoEngine {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            camera: Mutex::new(Camera {
                say_off: OPEN_THE_WAY,
                ..Camera::default()
            }),
            fresh: Notify::new(),
            own: Screen::default(),
            peer: Screen::default(),
            network: Network::new(),
            whole_wanted: AtomicBool::new(false),
        })
    }

    pub(crate) fn estimator(&self) -> Estimator {
        Estimator::start(Arc::clone(&self.network))
    }

    pub(crate) fn set_camera(&self, on: bool) {
        let mut camera = self.camera.lock().expect("camera");
        if camera.on == on || camera.end {
            return;
        }
        camera.on = on;
        camera.picture = None;
        camera.say_off = if on { 0 } else { SAY_OFF };
        if on {
            self.network.restart.store(true, Ordering::Relaxed);
            self.whole_wanted.store(true, Ordering::Relaxed);
        } else {
            self.own.show(None);
        }
        drop(camera);
        self.fresh.notify_one();
    }

    pub(crate) fn camera_is_on(&self) -> bool {
        self.camera.lock().expect("camera").on
    }

    /// A picture that comes after the camera was turned off is dropped.
    pub(crate) fn push_camera(&self, frame: &CameraFrame<'_>) {
        if !self.camera.lock().expect("camera").on {
            return;
        }
        let Some(picture) = frame.upright() else {
            return;
        };
        let mut camera = self.camera.lock().expect("camera");
        if camera.on {
            self.own.show(Some(picture.clone()));
            camera.picture = Some(picture);
            drop(camera);
            self.fresh.notify_one();
        }
    }

    /// What to tell the other side next. Waits while there is nothing, until the call ends.
    pub(crate) async fn next(&self) -> Option<Next> {
        loop {
            {
                let mut camera = self.camera.lock().expect("camera");
                if camera.end {
                    return None;
                }
                if let Some(picture) = camera.picture.take() {
                    return Some(Next::Picture(picture));
                }
                if camera.say_off > 0 {
                    camera.say_off -= 1;
                    return Some(Next::Off);
                }
            }
            self.fresh.notified().await;
        }
    }

    pub(crate) fn want_whole(&self) {
        self.whole_wanted.store(true, Ordering::Relaxed);
    }

    /// How long a packet of `bytes` takes at two and a half times the rate. A large picture sent
    /// at once would hold up the voice.
    pub(crate) fn pace(&self, bytes: usize) -> Duration {
        Duration::from_secs_f64(bytes as f64 * 8.0 / (f64::from(self.network.for_pictures()) * 2.5))
    }

    pub(crate) fn stop(&self) {
        *self.camera.lock().expect("camera") = Camera {
            end: true,
            ..Camera::default()
        };
        self.fresh.notify_one();
        self.own.show(None);
        self.peer.show(None);
    }
}

/// Makes the pictures small enough to send.
#[derive(Default)]
pub(crate) struct Shrinker {
    encoder: Option<Encoder>,
    small: bool,
    last: Option<Instant>,
    /// Seconds from one picture to the next. A camera takes fewer in the dark.
    every: f64,
    last_whole: Option<Instant>,
}

impl Shrinker {
    /// Nothing if the rate does not allow this one.
    pub(crate) fn shrink(
        &mut self,
        engine: &VideoEngine,
        picture: Yuv,
        now: Instant,
    ) -> Option<Bytes> {
        let since = self.last.replace(now).map_or(1.0, |last| (now - last).as_secs_f64());
        self.every = if since >= 0.5 { 1.0 / 24.0 } else { self.every * 0.9 + since * 0.1 };
        let rate = engine.network.for_pictures();
        let fps = (1.0 / self.every).round().clamp(5.0, 30.0) as u32;
        self.small = rate < if self.small { LARGE_FROM } else { SMALL_BELOW };
        let picture = if self.small {
            picture.scaled((picture.width / 4 * 2).max(2), (picture.height / 4 * 2).max(2))
        } else {
            picture
        };
        let size = (picture.width, picture.height);
        match &mut self.encoder {
            Some(encoder) if (encoder.config().width, encoder.config().height) == size => {
                encoder.set_rates(rate, fps);
            }
            other => *other = Encoder::new(EncoderConfig::new(size.0, size.1, fps, rate)).ok(),
        }
        // Everyone who asks gets the same one, and it is large.
        let soon = self.last_whole.is_some_and(|last| now - last < ASK_AGAIN / 2);
        let whole = !soon && engine.whole_wanted.swap(false, Ordering::Relaxed);
        let EncodedFrame { data, keyframe, .. } =
            self.encoder.as_mut()?.encode(&picture.picture(), whole).ok()??;
        if keyframe {
            self.last_whole = Some(now);
        }
        Some(data.into())
    }
}

/// The packets of one picture, without their RTP headers.
pub(crate) fn pieces(data: &Bytes) -> Vec<Bytes> {
    data.chunks(MAX_PIECE)
        .enumerate()
        .map(|(n, chunk)| {
            let mut piece = BytesMut::with_capacity(chunk.len() + 1);
            piece.put_u8(if n == 0 { 0x10 } else { 0 });
            piece.put_slice(chunk);
            piece.freeze()
        })
        .collect()
}

struct Piece {
    first: bool,
    last: bool,
    data: Bytes,
}

impl Piece {
    /// The first piece of a picture that needs no other one.
    fn starts_whole(&self) -> bool {
        self.first && self.data[0] & 1 == 0
    }
}

/// Puts the pictures together again, in order. One that misses a piece also spoils those after
/// it, up to the next one that stands alone.
#[derive(Default)]
pub(crate) struct Assembler {
    waiting: BTreeMap<i64, Piece>,
    newest: Option<i64>,
    /// The piece that has to come next. Without it, a picture that stands alone is needed.
    next: Option<i64>,
    stuck: Option<(i64, Instant)>,
    ask_at: Option<Instant>,
}

impl Assembler {
    pub(crate) fn push(&mut self, seq: u16, last: bool, payload: &Bytes, now: Instant) {
        let mut head = Vp8Packet::default();
        let Ok(data) = head.depacketize(payload) else {
            return;
        };
        let newest = self.newest.unwrap_or(i64::from(seq));
        // The number has 16 bits and starts again after them.
        let n = newest + i64::from(seq.wrapping_sub(newest as u16) as i16);
        if self.next.is_some_and(|next| n < next) || n <= newest - MAX_WAITING {
            return;
        }
        if self.newest.is_none() {
            self.ask_at = Some(now + GIVE_UP);
        }
        self.newest = Some(newest.max(n));
        let first = head.s == 1 && head.pid == 0;
        self.waiting.insert(n, Piece { first, last, data });
    }

    pub(crate) fn pop(&mut self, now: Instant) -> Option<Bytes> {
        loop {
            let Some(start) = self.next else {
                let newest = self.newest?;
                self.waiting.retain(|n, _| *n > newest - MAX_WAITING);
                let (&whole, _) = self.waiting.iter().find(|(_, piece)| piece.starts_whole())?;
                self.waiting = self.waiting.split_off(&whole);
                self.next = Some(whole);
                self.ask_at = None;
                continue;
            };
            let have = (start..).take_while(|n| self.waiting.contains_key(n));
            let Some(end) = have.clone().find(|n| self.waiting[n].last) else {
                let missing = start + have.count() as i64;
                if self.newest.is_none_or(|newest| newest < missing) {
                    self.stuck = None;
                    return None;
                }
                let since = match self.stuck {
                    Some((at, since)) if at == missing => since,
                    _ => now,
                };
                self.stuck = Some((missing, since));
                if now - since < GIVE_UP {
                    return None;
                }
                self.lost(now);
                continue;
            };
            let after = self.waiting.split_off(&(end + 1));
            let picture = std::mem::replace(&mut self.waiting, after);
            self.next = Some(end + 1);
            self.stuck = None;
            let mut data = BytesMut::new();
            picture.values().for_each(|piece| data.put_slice(&piece.data));
            return Some(data.freeze());
        }
    }

    /// Nothing can be shown before the next picture that stands alone.
    pub(crate) fn lost(&mut self, now: Instant) {
        if let Some(from) = self.next.take() {
            self.waiting = self.waiting.split_off(&(from + 1));
        }
        self.stuck = None;
        self.ask_at = Some(now);
    }

    /// Whether to ask the other side for a picture that stands alone.
    pub(crate) fn asks(&mut self, now: Instant) -> bool {
        let ask = self.ask_at.is_some_and(|at| at <= now);
        if ask {
            self.ask_at = Some(now + ASK_AGAIN);
        }
        ask
    }
}

pub(crate) struct Opener(vp8_decoder::Decoder);

impl Opener {
    pub(crate) fn new() -> Self {
        let mut decoder = vp8_decoder::Decoder::new();
        decoder.set_max_pixels(MAX_PIXELS);
        Self(decoder)
    }

    /// `Err` if it needs a picture that stands alone.
    pub(crate) fn open(&mut self, data: &[u8]) -> Result<Option<Yuv>, ()> {
        let picture = self.0.decode(data).map_err(|_| ())?;
        Ok(picture.map(|p| Yuv {
            width: p.width,
            height: p.height,
            data: p.to_i420(),
        }))
    }
}

/// Whether the side that wrote this sends pictures. Versions before 0.15 do not.
pub(crate) fn sends_video(sdp: &str) -> bool {
    let mut video = false;
    for line in sdp.lines().map(str::trim) {
        if let Some(media) = line.strip_prefix("m=") {
            video = media.starts_with("video ") && !media.starts_with("video 0 ");
        } else if video && (line == "a=sendrecv" || line == "a=sendonly") {
            return true;
        }
    }
    false
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A wall with a pattern and something round that moves in front of it.
    pub(crate) fn scene(width: u32, height: u32, n: u32) -> Yuv {
        let (w, h) = (width as i32, height as i32);
        let middle = (w / 2 + (n as i32 * 3) % (w / 4), h / 2);
        let inside =
            |x: i32, y: i32| (x - middle.0).pow(2) + (y - middle.1).pow(2) < (h / 4).pow(2);
        let mut data = Vec::new();
        for y in 0..h {
            data.extend((0..w).map(|x| match inside(x, y) {
                true => 190,
                false => 60 + ((x / 16 + y / 16) % 2 * 40) as u8,
            }));
        }
        for (wall, ball) in [(140, 100), (110, 170)] {
            for y in 0..h / 2 {
                data.extend((0..w / 2).map(|x| if inside(x * 2, y * 2) { ball } else { wall }));
            }
        }
        Yuv { width, height, data }
    }

    /// The same as a camera would give it.
    pub(crate) fn film(picture: &Yuv) -> CameraFrame<'_> {
        let (w, h) = (picture.width as usize, picture.height as usize);
        let (y, colours) = picture.data.split_at(w * h);
        let (u, v) = colours.split_at(w * h / 4);
        CameraFrame {
            width: picture.width,
            height: picture.height,
            y,
            u,
            v,
            y_stride: w,
            uv_stride: w / 2,
            uv_step: 1,
            turn: 0,
        }
    }

    pub(crate) fn difference(a: &Yuv, b: &Yuv) -> f64 {
        assert_eq!((a.width, a.height), (b.width, b.height));
        let sum: u64 = a.data.iter().zip(&b.data).map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
        sum as f64 / a.data.len() as f64
    }

    fn frame(y: &[u8], turn: u32) -> CameraFrame<'_> {
        CameraFrame {
            width: 4,
            height: 2,
            y,
            u: &[1, 9, 2],
            v: &[3, 9, 4],
            y_stride: 5,
            uv_stride: 5,
            uv_step: 2,
            turn,
        }
    }

    #[test]
    fn a_picture_is_turned_upright() {
        // The ninth is not part of the picture, and the last row ends with it.
        let y = [1, 2, 3, 4, 0, 5, 6, 7, 8];
        let upright =
            |turn| frame(&y, turn).upright().map(|p| (p.width, p.height, p.data)).unwrap();
        assert_eq!(upright(0), (4, 2, vec![1, 2, 3, 4, 5, 6, 7, 8, 1, 2, 3, 4]));
        assert_eq!(upright(90), (2, 4, vec![5, 1, 6, 2, 7, 3, 8, 4, 1, 2, 3, 4]));
        assert_eq!(upright(180), (4, 2, vec![8, 7, 6, 5, 4, 3, 2, 1, 2, 1, 4, 3]));
        assert_eq!(upright(270), (2, 4, vec![4, 8, 3, 7, 2, 6, 1, 5, 2, 1, 4, 3]));
        assert!(frame(&y[..8], 0).upright().is_none(), "a plane that is too short");
    }

    #[test]
    fn a_large_picture_is_made_smaller() {
        let planes = vec![100; 1920 * 1080];
        let frame = CameraFrame {
            width: 1920,
            height: 1080,
            y: &planes,
            u: &planes,
            v: &planes,
            y_stride: 1920,
            uv_stride: 960,
            uv_step: 1,
            turn: 90,
        };
        let upright = frame.upright().unwrap();
        assert_eq!((upright.width, upright.height), (360, 640));
    }

    #[test]
    fn colours_come_out_right() {
        let colour = |y, u, v| {
            let picture = Yuv { width: 2, height: 2, data: vec![y, y, y, y, u, v] };
            picture.to_rgba()[..4].to_vec()
        };
        assert_eq!(colour(0, 128, 128), [0, 0, 0, 255]);
        assert_eq!(colour(255, 128, 128), [255, 255, 255, 255]);
        let near = |a: Vec<u8>, b: [u8; 4]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2);
        assert!(near(colour(76, 85, 255), [255, 0, 0, 255]), "red");
        assert!(near(colour(150, 44, 21), [0, 255, 0, 255]), "green");
        assert!(near(colour(29, 255, 107), [0, 0, 255, 255]), "blue");
    }

    /// The way of [count] pictures to the other side. [lose] says which packets do not arrive,
    /// and after how many others they do.
    fn way(count: u32, lose: impl Fn(u32) -> Option<u32>) -> (Vec<(u32, Yuv)>, u32) {
        let engine = VideoEngine::new();
        let (mut shrinker, mut assembler, mut opener) =
            (Shrinker::default(), Assembler::default(), Opener::new());
        let start = Instant::now();
        let (mut seq, mut sent) = (65_500u16, 0u32);
        let mut later: Vec<(u32, u16, bool, Bytes)> = Vec::new();
        let (mut shown, mut asked) = (Vec::new(), 0);
        for n in 0..count {
            let now = start + Duration::from_millis(u64::from(n) * 42);
            let Some(data) = shrinker.shrink(&engine, scene(320, 240, n), now) else { continue };
            let pieces = pieces(&data);
            let count = pieces.len();
            for (at, piece) in pieces.into_iter().enumerate() {
                let last = at + 1 == count;
                match lose(sent) {
                    Some(u32::MAX) => {}
                    Some(others) => later.push((sent + others, seq, last, piece)),
                    None => assembler.push(seq, last, &piece, now),
                }
                for (_, seq, last, piece) in later.extract_if(.., |(at, ..)| *at <= sent) {
                    assembler.push(seq, last, &piece, now);
                }
                sent += 1;
                seq = seq.wrapping_add(1);
            }
            while let Some(data) = assembler.pop(now) {
                match opener.open(&data) {
                    Ok(picture) => shown.extend(picture.map(|p| (n, p))),
                    Err(()) => assembler.lost(now),
                }
            }
            if assembler.asks(now) {
                asked += 1;
                engine.want_whole();
            }
        }
        (shown, asked)
    }

    #[test]
    fn every_picture_arrives() {
        let (shown, asked) = way(60, |_| None);
        assert_eq!((shown.len(), asked), (60, 0));
        let differences = shown.iter().map(|(n, p)| difference(p, &scene(320, 240, *n)));
        let worst = differences.fold(0.0, f64::max);
        assert!(worst < 4.0, "pictures differ by {worst}");
    }

    #[test]
    fn a_late_packet_is_waited_for() {
        // Every ninth packet comes only after six others.
        let (shown, asked) = way(60, |sent| (sent % 9 == 4).then_some(6));
        assert!(shown.len() >= 55, "{} of 60", shown.len());
        assert_eq!(asked, 0);
        // The last one is the same as if nothing had been late.
        let (n, last) = shown.last().unwrap();
        assert!(difference(last, &scene(320, 240, *n)) < 6.0);
    }

    #[test]
    fn a_lost_packet_ends_in_a_new_whole_picture() {
        let (shown, asked) = way(72, |sent| (sent == 30).then_some(u32::MAX));
        assert_eq!(asked, 1);
        // 350 ms until it is given up, and a moment until the new one is there.
        assert!(shown.len() >= 58, "{} of 72", shown.len());
        for (n, picture) in &shown {
            // What is shown is right: nothing is built on a picture that is missing.
            assert!(difference(picture, &scene(320, 240, *n)) < 20.0, "picture {n}");
        }
        assert_eq!(shown.last().unwrap().0, 71);
    }

    #[test]
    fn a_slow_network_gets_smaller_pictures() {
        let engine = VideoEngine::new();
        let mut shrinker = Shrinker::default();
        let mut size_at = |kbits: f64, from: u32| {
            engine.network.rate.store((kbits * 1000.0).to_bits(), Ordering::Relaxed);
            let start = Instant::now() + Duration::from_secs(u64::from(from));
            let (mut bytes, mut width) = (0, 0);
            for n in 0..48 {
                let now = start + Duration::from_millis(n * 42);
                if let Some(data) = shrinker.shrink(&engine, scene(640, 480, n as u32 * 3), now) {
                    bytes += data.len();
                    width = Opener::new().open(&data).ok().flatten().map_or(width, |p| p.width);
                }
            }
            (width, bytes * 8 / 2_000)
        };
        let (wide, _) = size_at(800.0, 0);
        let (narrow, slow) = size_at(150.0, 10);
        let (again, _) = size_at(800.0, 20);
        assert_eq!((wide, narrow, again), (640, 320, 640));
        assert!(slow < 150, "{slow} kbit/s");
    }

    /// What the control finds for a line of `kbits`, when as much is sent as it allows. The
    /// queue in front of the line holds 400 ms.
    fn found(estimator: &mut Estimator, start: Instant, from: u32, kbits: f64) -> f64 {
        let (mut free, mut id) = (0.0f64, 0);
        let mut found = Vec::new();
        for round in from..from + 200 {
            let begin = f64::from(round) * 0.1;
            let count = (estimator.target_bitrate() * 0.1 / 8_000.0).ceil() as u32;
            let reports: Vec<_> = (0..count)
                .map(|n| {
                    let left = begin + 0.1 * f64::from(n) / f64::from(count);
                    let arrived = free - left < 0.4;
                    if arrived {
                        free = free.max(left) + 8.0 / kbits;
                    }
                    id += 1;
                    PacketReport {
                        ssrc: 1,
                        id,
                        rtp_sequence_number: id as u16,
                        is_twcc: true,
                        twcc_sequence_number: id as u16,
                        size: 1_000,
                        arrived,
                        departure: start + Duration::from_secs_f64(left),
                        // Its clock has nothing to do with ours.
                        arrival: arrived.then(|| Duration::from_secs_f64(free + 77.0)),
                        ecn: Default::default(),
                    }
                })
                .collect();
            estimator.on_reports(start + Duration::from_secs_f64(begin + 0.2), &reports);
            if round >= from + 100 {
                found.push(estimator.target_bitrate() / 1_000.0);
            }
        }
        found.iter().sum::<f64>() / found.len() as f64
    }

    #[test]
    fn the_rate_follows_the_line() {
        let mut estimator = Estimator::start(Network::new());
        let start = Instant::now();
        for (n, line) in [2_000.0, 300.0, 150.0, 700.0].into_iter().enumerate() {
            let rate = found(&mut estimator, start, n as u32 * 200, line);
            let most = line.min(MAX_RATE / 1_000.0);
            assert!(rate > most * 0.7 && rate < most * 1.05, "{rate} of {line} kbit/s");
        }
    }

    #[tokio::test]
    async fn the_camera_is_off_when_it_was_turned_off() {
        let engine = VideoEngine::new();
        let y = [1, 2, 3, 4, 0, 5, 6, 7, 8];
        engine.push_camera(&frame(&y, 0));
        assert!(engine.own.wait(0, Duration::ZERO).is_none(), "it was never turned on");
        engine.set_camera(true);
        engine.push_camera(&frame(&y, 0));
        let (seen, picture) = engine.own.wait(0, Duration::ZERO).unwrap();
        assert!(picture.is_some());
        assert!(matches!(engine.next().await, Some(Next::Picture(_))));
        engine.set_camera(false);
        engine.push_camera(&frame(&y, 0));
        let (_, picture) = engine.own.wait(seen, Duration::ZERO).unwrap();
        assert!(picture.is_none());
        for _ in 0..SAY_OFF {
            assert!(matches!(engine.next().await, Some(Next::Off)));
        }
        assert!(tokio::time::timeout(Duration::from_millis(20), engine.next()).await.is_err());
        engine.stop();
        assert!(engine.next().await.is_none());
    }

    #[test]
    fn the_word_that_the_camera_is_off_gets_through() {
        let mut assembler = Assembler::default();
        let now = Instant::now();
        let piece = pieces(&Bytes::from_static(OFF)).remove(0);
        assembler.push(7, true, &piece, now);
        assert_eq!(assembler.pop(now).as_deref(), Some(OFF));
        assert!(!assembler.asks(now + GIVE_UP));
    }

    #[test]
    fn older_versions_send_no_pictures() {
        let voice = "v=0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=sendrecv\r\n";
        let with = |how: &str| format!("{voice}m=video 9 UDP/TLS/RTP/SAVPF 96\r\na={how}\r\n");
        assert!(!sends_video(voice));
        assert!(!sends_video(&with("recvonly")));
        assert!(sends_video(&with("sendrecv")));
        assert!(!sends_video(&with("sendrecv").replace("video 9", "video 0")));
    }
}
