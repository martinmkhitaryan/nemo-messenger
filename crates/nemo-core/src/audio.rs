//! Capture, AEC/AGC/NS, Opus encode/decode for 1:1 calls (ADR-0028).
//!
//! Platform shells push 16-bit PCM (`javax.sound` on desktop, `org.webrtc` on
//! Android). This module runs APM on desktop Unix and Opus on every target,
//! then writes samples onto webrtc-rs.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::Notify;
use tokio::time::timeout;

use crate::error::{CoreError, Result};
use crate::playout::Playout;

pub const SAMPLE_RATE: u32 = 48_000;
pub const FRAME_MONO: usize = 960; // 20 ms @ 48 kHz
const FRAME_TIME: Duration = Duration::from_millis(20);
/// Without anything from the microphone for this long, silence is sent. Some microphones
/// deliver their sound in lumps. Silence between two of them would cut the voice up.
const MIC_LATE: Duration = Duration::from_millis(200);
#[cfg(not(target_os = "android"))]
const APM_CHUNK: usize = 480; // 10 ms @ 48 kHz
const CAPTURE_CAP: usize = SAMPLE_RATE as usize / 5; // 200 ms
/// The longest frame that Opus has, 120 ms.
const MAX_FRAME: usize = 6 * FRAME_MONO;
/// The largest packet that Opus recommends to have room for.
const MAX_PACKET: usize = 4000;

/// One voice. The other side is told about two channels, as WebRTC always has it.
const VOICE: i32 = 1;

pub struct Encoder(*mut libopus_sys::OpusEncoder);

unsafe impl Send for Encoder {}

impl Encoder {
    pub fn new(cbr: bool) -> Result<Self> {
        let mut err = 0;
        let enc = unsafe {
            libopus_sys::opus_encoder_create(
                SAMPLE_RATE as i32,
                VOICE,
                libopus_sys::OPUS_APPLICATION_VOIP as i32,
                &mut err,
            )
        };
        if enc.is_null() || err != libopus_sys::OPUS_OK as i32 {
            return Err(CoreError::Call(format!("opus encoder: {err}")));
        }
        let set = |request: u32, value: i32| unsafe {
            libopus_sys::opus_encoder_ctl(enc, request as i32, value);
        };
        set(libopus_sys::OPUS_SET_BITRATE_REQUEST, 32_000);
        // Every packet carries the one before it again. Opus does so only when it expects losses.
        set(libopus_sys::OPUS_SET_INBAND_FEC_REQUEST, 1);
        set(libopus_sys::OPUS_SET_PACKET_LOSS_PERC_REQUEST, 10);
        if cbr {
            set(libopus_sys::OPUS_SET_VBR_REQUEST, 0);
            set(libopus_sys::OPUS_SET_DTX_REQUEST, 0);
        }
        Ok(Self(enc))
    }

    pub fn encode(&mut self, pcm: &[i16]) -> Result<Vec<u8>> {
        if pcm.len() != FRAME_MONO {
            return Err(CoreError::Call("opus frame size".into()));
        }
        let mut packet = vec![0u8; MAX_PACKET];
        let n = unsafe {
            libopus_sys::opus_encode(
                self.0,
                pcm.as_ptr(),
                FRAME_MONO as i32,
                packet.as_mut_ptr(),
                packet.len() as i32,
            )
        };
        if n < 0 {
            return Err(CoreError::Call(format!("opus encode {n}")));
        }
        packet.truncate(n as usize);
        Ok(packet)
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe { libopus_sys::opus_encoder_destroy(self.0) }
    }
}

pub struct Decoder(*mut libopus_sys::OpusDecoder);

unsafe impl Send for Decoder {}

impl Decoder {
    pub fn new() -> Result<Self> {
        let mut err = 0;
        let dec =
            unsafe { libopus_sys::opus_decoder_create(SAMPLE_RATE as i32, VOICE, &mut err) };
        if dec.is_null() || err != libopus_sys::OPUS_OK as i32 {
            return Err(CoreError::Call(format!("opus decoder: {err}")));
        }
        Ok(Self(dec))
    }

    pub fn decode(&mut self, packet: &[u8]) -> Result<Vec<i16>> {
        self.run(Some(packet), MAX_FRAME, false)
    }

    /// The lost frame before `packet`.
    pub fn restore_before(&mut self, packet: &[u8]) -> Result<Vec<i16>> {
        self.run(Some(packet), FRAME_MONO, true)
    }

    /// Goes on for a frame like what was heard last.
    pub fn invent(&mut self) -> Result<Vec<i16>> {
        self.run(None, FRAME_MONO, false)
    }

    fn run(&mut self, packet: Option<&[u8]>, max: usize, before: bool) -> Result<Vec<i16>> {
        let mut pcm = vec![0i16; max];
        let (data, len) = packet.map_or((std::ptr::null(), 0), |p| (p.as_ptr(), p.len()));
        let n = unsafe {
            libopus_sys::opus_decode(
                self.0,
                data,
                len as i32,
                pcm.as_mut_ptr(),
                max as i32,
                i32::from(before),
            )
        };
        if n < 0 {
            return Err(CoreError::Call(format!("opus decode {n}")));
        }
        pcm.truncate(n as usize);
        Ok(pcm)
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe { libopus_sys::opus_decoder_destroy(self.0) }
    }
}

pub struct AudioEngine {
    capture: Mutex<VecDeque<i16>>,
    recorded: Notify,
    mic_silent: AtomicBool,
    encoder: Mutex<Encoder>,
    playout: Mutex<Playout>,
    #[cfg(not(target_os = "android"))]
    apm: Option<webrtc_audio_processing::Processor>,
}

impl AudioEngine {
    pub fn new(cbr: bool) -> Result<Arc<Self>> {
        #[cfg(not(target_os = "android"))]
        let apm = make_apm();
        Ok(Arc::new(Self {
            capture: Mutex::new(VecDeque::new()),
            recorded: Notify::new(),
            mic_silent: AtomicBool::new(false),
            encoder: Mutex::new(Encoder::new(cbr)?),
            playout: Mutex::new(Playout::new()?),
            #[cfg(not(target_os = "android"))]
            apm,
        }))
    }

    #[cfg(test)]
    pub fn has_apm(&self) -> bool {
        #[cfg(not(target_os = "android"))]
        {
            self.apm.is_some()
        }
        #[cfg(target_os = "android")]
        {
            false
        }
    }

    pub fn stop(&self) {
        self.forget_capture();
        if let Ok(mut playout) = self.playout.lock() {
            playout.clear();
        }
    }

    /// What the microphone recorded before the other side could hear it.
    pub fn forget_capture(&self) {
        if let Ok(mut q) = self.capture.lock() {
            q.clear();
        }
    }

    pub fn push_capture(&self, samples: &[i16], sample_rate: u32, channels: u32) {
        let mono = to_mono(samples, channels.max(1) as usize);
        let pcm = resample(&mono, sample_rate.max(1), SAMPLE_RATE);
        if let Ok(mut q) = self.capture.lock() {
            q.extend(pcm);
            let old = q.len().saturating_sub(CAPTURE_CAP);
            q.drain(..old);
        }
        self.recorded.notify_one();
    }

    /// The next frame from the microphone, as soon as it is complete. The
    /// microphone sets the pace: a timer of our own would fall behind it.
    pub async fn next_capture_frame(&self) -> Vec<i16> {
        loop {
            if let Some(mut frame) = self.take_capture_frame() {
                self.mic_silent.store(false, Ordering::Relaxed);
                self.process_capture(&mut frame);
                return frame;
            }
            let wait = if self.mic_silent.load(Ordering::Relaxed) {
                FRAME_TIME
            } else {
                MIC_LATE
            };
            if timeout(wait, self.recorded.notified()).await.is_err() {
                self.mic_silent.store(true, Ordering::Relaxed);
                return vec![0; FRAME_MONO];
            }
        }
    }

    fn take_capture_frame(&self) -> Option<Vec<i16>> {
        let mut q = self.capture.lock().ok()?;
        (q.len() >= FRAME_MONO).then(|| q.drain(..FRAME_MONO).collect())
    }

    pub fn encode_frame(&self, mono: &[i16]) -> Result<Vec<u8>> {
        self.encoder
            .lock()
            .map_err(|_| CoreError::Call("opus lock".into()))?
            .encode(mono)
    }

    /// A packet from the network. It is decoded when it is its turn to be played.
    pub fn receive(&self, sequence_number: u16, payload: &[u8]) {
        if let Ok(mut playout) = self.playout.lock() {
            playout.insert(sequence_number, payload);
        }
    }

    pub fn pull_playback(&self, max_samples: usize) -> Vec<i16> {
        let mut mono = match self.playout.lock() {
            Ok(mut playout) => playout.pull(max_samples),
            Err(_) => return Vec::new(),
        };
        self.process_render(&mut mono);
        mono
    }

    fn process_capture(&self, mono: &mut [i16]) {
        #[cfg(not(target_os = "android"))]
        if let Some(apm) = self.apm.as_ref() {
            for chunk in mono.chunks_mut(APM_CHUNK) {
                if chunk.len() != APM_CHUNK {
                    break;
                }
                let ch: Vec<f32> = chunk.iter().map(|&s| s as f32 / 32768.0).collect();
                let mut frame = vec![ch];
                if apm.process_capture_frame(&mut frame).is_ok() {
                    for (dst, src) in chunk.iter_mut().zip(frame[0].iter()) {
                        *dst = (src.clamp(-1.0, 1.0) * 32767.0) as i16;
                    }
                }
            }
        }
        #[cfg(target_os = "android")]
        {
            let _ = mono;
        }
    }

    fn process_render(&self, mono: &mut [i16]) {
        #[cfg(not(target_os = "android"))]
        if let Some(apm) = self.apm.as_ref() {
            for chunk in mono.chunks_mut(APM_CHUNK) {
                if chunk.len() != APM_CHUNK {
                    break;
                }
                let ch: Vec<f32> = chunk.iter().map(|&s| s as f32 / 32768.0).collect();
                let mut frame = vec![ch];
                let _ = apm.process_render_frame(&mut frame);
                for (dst, src) in chunk.iter_mut().zip(frame[0].iter()) {
                    *dst = (src.clamp(-1.0, 1.0) * 32767.0) as i16;
                }
            }
        }
        #[cfg(target_os = "android")]
        {
            let _ = mono;
        }
    }
}

#[cfg(not(target_os = "android"))]
fn make_apm() -> Option<webrtc_audio_processing::Processor> {
    use webrtc_audio_processing::config::{
        EchoCanceller, GainController, GainController1, GainControllerMode, HighPassFilter,
        NoiseSuppression,
    };
    use webrtc_audio_processing::{Config, Processor};

    let ap = Processor::new(SAMPLE_RATE).ok()?;
    ap.set_config(Config {
        echo_canceller: Some(EchoCanceller::default()),
        noise_suppression: Some(NoiseSuppression::default()),
        high_pass_filter: Some(HighPassFilter::default()),
        gain_controller: Some(GainController::GainController1(GainController1 {
            mode: GainControllerMode::AdaptiveDigital,
            analog_gain_controller: None,
            ..GainController1::default()
        })),
        ..Config::default()
    });
    Some(ap)
}

fn to_mono(samples: &[i16], channels: usize) -> Vec<i16> {
    if channels <= 1 {
        return samples.to_vec();
    }
    samples
        .chunks(channels)
        .map(|frame| {
            let sum: i32 = frame.iter().map(|s| *s as i32).sum();
            (sum / channels as i32) as i16
        })
        .collect()
}

fn resample(input: &[i16], from: u32, to: u32) -> Vec<i16> {
    if from == 0 || to == 0 || input.is_empty() {
        return Vec::new();
    }
    if from == to {
        return input.to_vec();
    }
    let out_len = (input.len() as u64 * to as u64 / from as u64).max(1) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let src = i as f64 * from as f64 / to as f64;
        let i0 = (src.floor() as usize).min(input.len() - 1);
        let i1 = (i0 + 1).min(input.len() - 1);
        let frac = src - i0 as f64;
        let s = input[i0] as f64 * (1.0 - frac) + input[i1] as f64 * frac;
        out.push(s.round().clamp(i16::MIN as f64, i16::MAX as f64) as i16);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opus_roundtrip_keeps_tone() {
        let eng = AudioEngine::new(false).expect("opus");
        let mut pcm = vec![0i16; FRAME_MONO];
        for (i, s) in pcm.iter_mut().enumerate() {
            *s = ((i as f32 * 440.0 * 2.0 * std::f32::consts::PI / SAMPLE_RATE as f32).sin()
                * 12_000.0) as i16;
        }
        let encoded = eng.encode_frame(&pcm).expect("encode");
        assert!(encoded.len() > 3);
        assert_ne!(encoded, vec![0xF8, 0xFF, 0xFE]);
        for seq in 0..3 {
            eng.receive(seq, &encoded);
        }
        let decoded = eng.pull_playback(3 * FRAME_MONO);
        let energy: i64 = decoded.iter().map(|s| i64::from(*s) * i64::from(*s)).sum();
        assert!(energy > 1_000_000, "energy={energy}");
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn apm_initializes_on_desktop() {
        let eng = AudioEngine::new(false).expect("opus");
        assert!(
            eng.has_apm(),
            "webrtc-audio-processing must init (ADR-0028)"
        );
    }

    fn tone() -> Vec<i16> {
        (0..FRAME_MONO)
            .map(|i| {
                ((i as f32 * 440.0 * 2.0 * std::f32::consts::PI / SAMPLE_RATE as f32).sin()
                    * 12_000.0) as i16
            })
            .collect()
    }

    #[test]
    fn private_opus_cbr_hides_silence_length() {
        let vbr = AudioEngine::new(false).expect("opus");
        let cbr = AudioEngine::new(true).expect("opus");
        let silence = vec![0i16; FRAME_MONO];
        let tone = tone();
        // After a while in the same state, once Opus has settled.
        let size = |eng: &AudioEngine, pcm: &[i16]| {
            (0..50).fold(0, |_, _| eng.encode_frame(pcm).expect("encode").len())
        };
        let (vbr_silent, vbr_tone) = (size(&vbr, &silence), size(&vbr, &tone));
        let (cbr_silent, cbr_tone) = (size(&cbr, &silence), size(&cbr, &tone));
        assert!(
            vbr_tone > vbr_silent + 8,
            "VBR should shrink silence: silent={vbr_silent} tone={vbr_tone}"
        );
        let delta = (cbr_silent as i32 - cbr_tone as i32).unsigned_abs();
        assert!(
            delta <= 4,
            "CBR packet sizes must not leak speech: silent={cbr_silent} tone={cbr_tone}"
        );
    }
    #[tokio::test]
    async fn the_microphone_sets_the_pace() {
        let eng = AudioEngine::new(false).expect("opus");
        // Ten frames at once: all of them go out without waiting.
        eng.push_capture(&vec![1_000; 10 * FRAME_MONO], SAMPLE_RATE, 1);
        let start = tokio::time::Instant::now();
        for _ in 0..10 {
            assert_eq!(eng.next_capture_frame().await.len(), FRAME_MONO);
        }
        assert!(start.elapsed() < MIC_LATE);
        // Without a microphone the other side still gets something.
        assert_eq!(eng.next_capture_frame().await, vec![0; FRAME_MONO]);
        assert!(start.elapsed() >= MIC_LATE);
    }

    #[tokio::test]
    async fn sound_that_comes_in_lumps_is_not_cut_up() {
        // Java hands over the sound of a microphone every 125 ms, all at once.
        const LUMP: Duration = Duration::from_millis(125);
        let eng = AudioEngine::new(false).expect("opus");
        let mic = eng.clone();
        tokio::spawn(async move {
            let sound: Vec<i16> = tone().into_iter().cycle().take(125 * 48).collect();
            let mut every = tokio::time::interval(LUMP);
            loop {
                every.tick().await;
                mic.push_capture(&sound, SAMPLE_RATE, 1);
            }
        });
        let start = tokio::time::Instant::now();
        let (mut sent, mut silent) = (0, 0);
        while start.elapsed() < 12 * LUMP {
            let frame = eng.next_capture_frame().await;
            sent += 1;
            silent += usize::from(frame.iter().all(|s| *s == 0));
        }
        assert_eq!(silent, 0, "{silent} of {sent} frames are silence");
    }

    #[test]
    fn an_old_recording_is_not_sent() {
        let eng = AudioEngine::new(false).expect("opus");
        eng.push_capture(&vec![0; 5 * CAPTURE_CAP], SAMPLE_RATE, 1);
        assert_eq!(eng.capture.lock().unwrap().len(), CAPTURE_CAP);
        eng.forget_capture();
        assert!(eng.take_capture_frame().is_none());
    }
}
