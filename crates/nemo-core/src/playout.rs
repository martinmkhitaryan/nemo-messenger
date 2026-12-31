//! The other side's voice on its way from the network to the loudspeaker.
//!
//! Packets come unevenly, or not at all. This buffer keeps just as many as it
//! takes to play without a gap. It grows when packets come too late and shrinks
//! again when they do not, by playing slightly slower or faster at the same pitch.

use std::collections::{BTreeMap, VecDeque};

use crate::audio::{Decoder, FRAME_MONO};
use crate::error::Result;

/// Never further behind than 400 ms. What is older is skipped.
const MAX_WAITING: i64 = 20;
/// Packets that have to be there before the sound starts.
const START_WAITING: i64 = 2;
/// A missing packet is replaced by similar sound for at most 100 ms, then it is quiet.
const MAX_INVENTED: i64 = 5;
/// Packets that were never needed for this many frames are too many.
const WINDOW: u32 = 50;
/// Up to this many, the buffer shrinks one packet at a time: they may be needed again.
const FEW: i64 = 3;
/// No more slowing down to wait for late packets above 200 ms.
const MAX_GROWN: i64 = 10;
/// A jump this large is a new stream, not a late packet.
const NEW_STREAM: i64 = 500;

/// A voice repeats itself every 2.5 to 10 ms.
const MIN_PERIOD: usize = FRAME_MONO / 8;
const MAX_PERIOD: usize = FRAME_MONO / 2;

pub struct Playout {
    decoder: Decoder,
    waiting: BTreeMap<i64, Vec<u8>>,
    /// The packet to play next. `None` before the first one.
    next: Option<i64>,
    newest: i64,
    /// Waiting for enough packets, at first or after a pause.
    starting: bool,
    /// Something was heard already. Before that, only the newest packets matter.
    played: bool,
    /// Frames played in place of packets that may still come.
    invented: i64,
    /// Samples to gain (positive) or to lose (negative) by playing slower or faster.
    correction: i64,
    /// The fewest packets that were left in this window, and its age.
    fewest: i64,
    frames: u32,
    ready: VecDeque<i16>,
}

impl Playout {
    pub fn new() -> Result<Self> {
        Ok(Self {
            decoder: Decoder::new()?,
            waiting: BTreeMap::new(),
            next: None,
            newest: 0,
            starting: true,
            played: false,
            invented: 0,
            correction: 0,
            fewest: i64::MAX,
            frames: 0,
            ready: VecDeque::new(),
        })
    }

    pub fn clear(&mut self) {
        self.waiting.clear();
        self.ready.clear();
        self.next = None;
        self.starting = true;
        self.played = false;
        self.invented = 0;
        self.correction = 0;
        self.new_window();
    }

    pub fn insert(&mut self, sequence_number: u16, payload: &[u8]) {
        if payload.is_empty() {
            return;
        }
        let distance = i64::from(sequence_number.wrapping_sub(self.newest as u16) as i16);
        if self.next.is_some() && distance.abs() > NEW_STREAM {
            self.clear();
        }
        let seq = match self.next {
            Some(_) => self.newest + distance,
            None => {
                self.newest = i64::from(sequence_number);
                self.newest
            }
        };
        let next = *self.next.get_or_insert(seq);
        if seq < next {
            if self.starting {
                self.next = Some(seq);
            } else {
                self.came_too_late(next - seq);
                return;
            }
        }
        self.newest = self.newest.max(seq);
        self.waiting.insert(seq, payload.to_vec());
        let keep = if self.played {
            MAX_WAITING
        } else {
            START_WAITING
        };
        let oldest = self.newest + 1 - keep;
        if self.next.is_some_and(|next| next < oldest) {
            self.waiting = self.waiting.split_off(&oldest);
            self.next = Some(oldest);
        }
    }

    /// Up to `max` samples. Nothing when there is nothing to play yet.
    pub fn pull(&mut self, max: usize) -> Vec<i16> {
        while self.ready.len() < max {
            let Some(frame) = self.next_frame() else {
                break;
            };
            let frame = self.correct(frame);
            self.ready.extend(frame);
        }
        let n = max.min(self.ready.len());
        self.ready.drain(..n).collect()
    }

    /// Packets from the next one to play to the newest one, missing ones included.
    fn behind(&self) -> i64 {
        self.next.map_or(0, |next| self.newest + 1 - next)
    }

    fn came_too_late(&mut self, by: i64) {
        if self.behind() < MAX_GROWN {
            self.correction = self.correction.max(by * FRAME_MONO as i64);
        }
        self.new_window();
    }

    fn next_frame(&mut self) -> Option<Vec<i16>> {
        let first = self.waiting.keys().next().copied();
        if self.starting {
            if self.behind() < START_WAITING {
                return None;
            }
            // What is missing before the first packet was lost during the pause.
            self.next = first;
            self.starting = false;
            self.played = true;
            self.invented = 0;
            self.new_window();
        }
        let mut next = self.next?;
        let Some(first) = first else {
            return self.invent();
        };
        // Lost packets that already have a replacement.
        let replaced = self.invented.min(first - next);
        next += replaced;
        self.invented = 0;
        let frame = if let Some(packet) = self.waiting.remove(&next) {
            self.decoder.decode(&packet)
        } else if first == next + 1 {
            // Every packet carries the one before it again, in lower quality.
            self.decoder.restore_before(&self.waiting[&first])
        } else {
            self.decoder.invent()
        };
        self.next = Some(next + 1);
        self.watch();
        Some(frame.unwrap_or_else(|_| vec![0; FRAME_MONO]))
    }

    /// Nothing has arrived in time.
    fn invent(&mut self) -> Option<Vec<i16>> {
        self.new_window();
        self.correction = self.correction.max(0);
        if self.invented == MAX_INVENTED {
            self.starting = true;
            return None;
        }
        self.invented += 1;
        self.decoder.invent().ok()
    }

    fn new_window(&mut self) {
        self.fewest = i64::MAX;
        self.frames = 0;
    }

    /// Shrink when some packets were always left over.
    fn watch(&mut self) {
        self.fewest = self.fewest.min(self.behind());
        self.frames += 1;
        if self.frames < WINDOW {
            return;
        }
        // One stays, for a packet that comes a little late.
        let spare = self.fewest - 1;
        if spare > 0 && self.correction == 0 {
            let lose = if spare > FEW { spare } else { 1 };
            self.correction = -lose * FRAME_MONO as i64;
        }
        self.new_window();
    }

    fn correct(&mut self, frame: Vec<i16>) -> Vec<i16> {
        if self.correction.unsigned_abs() < MIN_PERIOD as u64 {
            self.correction = 0;
            return frame;
        }
        let slower = self.correction > 0;
        let max = MAX_PERIOD.min(self.correction.unsigned_abs() as usize);
        let Some(period) = period(&frame, max) else {
            return frame;
        };
        let period_len = period as i64;
        self.correction -= if slower { period_len } else { -period_len };
        if slower {
            repeat_period(&frame, period)
        } else {
            leave_out_period(&frame, period)
        }
    }
}

/// After how many samples the sound repeats itself. `None` when a cut would be heard.
fn period(frame: &[i16], max: usize) -> Option<usize> {
    if frame.len() < 2 * MAX_PERIOD || max < MIN_PERIOD {
        return None;
    }
    let at = |i: usize| f32::from(frame[i]);
    let power = |from: usize| {
        (from..from + MAX_PERIOD)
            .step_by(2)
            .map(|i| at(i) * at(i))
            .sum::<f32>()
    };
    let start = power(0);
    // Below this, speech is a pause.
    const QUIET: f32 = 100.0 * 100.0 * (MAX_PERIOD / 2) as f32;
    if start < QUIET && power(MAX_PERIOD) < QUIET {
        return Some(max);
    }
    let (best, likeness) = (MIN_PERIOD..=max)
        .step_by(2)
        .map(|lag| {
            let same = (0..MAX_PERIOD)
                .step_by(2)
                .map(|i| at(i) * at(i + lag))
                .sum::<f32>();
            (lag, same / (start * power(lag)).sqrt().max(1.0))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    (likeness > 0.7).then_some(best)
}

/// Fades from `a` to `b`.
fn fade<'a>(a: &'a [i16], b: &'a [i16]) -> impl Iterator<Item = i16> + 'a {
    let len = a.len().min(b.len()) as f32;
    a.iter().zip(b).enumerate().map(move |(i, (&a, &b))| {
        let t = i as f32 / len;
        (f32::from(a) * (1.0 - t) + f32::from(b) * t) as i16
    })
}

fn leave_out_period(frame: &[i16], period: usize) -> Vec<i16> {
    fade(&frame[..period], &frame[period..2 * period])
        .chain(frame[2 * period..].iter().copied())
        .collect()
}

fn repeat_period(frame: &[i16], period: usize) -> Vec<i16> {
    let (first, second) = (&frame[..period], &frame[period..2 * period]);
    first
        .iter()
        .copied()
        .chain(fade(second, first))
        .chain(frame[period..].iter().copied())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::Encoder;

    const FRAME_MS: f64 = 20.0;

    /// A voice-like sound with a pitch of 150 Hz.
    fn voice(i: usize) -> Vec<i16> {
        (0..FRAME_MONO)
            .map(|k| {
                let t = (i * FRAME_MONO + k) as f64 / 48_000.0 * std::f64::consts::TAU;
                ((t * 150.0).sin() * 6_000.0 + (t * 450.0).sin() * 3_000.0) as i16
            })
            .collect()
    }

    #[derive(Debug, Default)]
    struct Heard {
        /// For every 20 ms: how many ms behind the microphone, or `None` when quiet.
        delay: Vec<Option<f64>>,
        invented: usize,
    }

    impl Heard {
        fn worst(&self, from_s: f64, to_s: f64) -> f64 {
            let at = |s: f64| ((s * 1e3 / FRAME_MS) as usize).min(self.delay.len());
            self.delay[at(from_s)..at(to_s)]
                .iter()
                .map(|d| d.unwrap_or(f64::INFINITY))
                .fold(0.0, f64::max)
        }
    }

    /// Plays `seconds` of a call. `network` says how long packet `i` takes, or that it is lost.
    /// `clock` is how much faster than ours the clock of the other side runs.
    fn call(seconds: usize, clock: f64, mut network: impl FnMut(usize) -> Option<f64>) -> Heard {
        let mut encoder = Encoder::new(false).unwrap();
        let mut playout = Playout::new().unwrap();
        let frames = seconds * 50;
        let mut packets: Vec<(f64, usize, Vec<u8>)> = (0..frames)
            .filter_map(|i| {
                let packet = encoder.encode(&voice(i)).unwrap();
                let sent = (i + 1) as f64 * FRAME_MS / clock;
                Some((sent + network(i)?, i, packet))
            })
            .collect();
        packets.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut packets = packets.into_iter().peekable();
        let mut heard = Heard::default();
        for tick in 0..frames {
            // The loudspeaker asks between two packets, like a real one.
            let now = (tick + 1) as f64 * FRAME_MS + 7.0;
            while let Some((_, i, packet)) = packets.next_if(|p| p.0 <= now) {
                // The numbers of a real call start anywhere, and start over.
                playout.insert((i as u16).wrapping_add(65_400), &packet);
            }
            let before = playout.invented;
            let sound = playout.pull(FRAME_MONO);
            heard.invented += usize::from(playout.invented > before);
            heard.delay.push((!sound.is_empty()).then(|| {
                let unplayed = playout.ready.len() as f64 / 48.0;
                let played = (playout.next.unwrap() - 65_400) as f64 * FRAME_MS / clock - unplayed;
                now - (played - FRAME_MS)
            }));
        }
        heard
    }

    /// The same numbers in every run, from 0 to 1.
    fn dice() -> impl FnMut() -> f64 {
        let mut x = 88_172_645_463_325_252u64;
        move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x % 1_000_000) as f64 / 1e6
        }
    }

    #[test]
    fn a_good_network_has_a_short_delay() {
        let heard = call(10, 1.0, |_| Some(20.0));
        assert_eq!(heard.invented, 0);
        assert!(heard.worst(1.0, 10.0) <= 90.0, "{}", heard.worst(1.0, 10.0));
    }

    #[test]
    fn a_loudspeaker_that_starts_late_plays_the_newest_sound() {
        let mut encoder = Encoder::new(false).unwrap();
        let mut playout = Playout::new().unwrap();
        for i in 0..30 {
            playout.insert(i, &encoder.encode(&voice(i.into())).unwrap());
        }
        assert_eq!(playout.pull(FRAME_MONO).len(), FRAME_MONO);
        assert_eq!(playout.behind(), START_WAITING - 1);
    }

    #[test]
    fn the_delay_is_short_again_after_a_stop() {
        // Nothing comes through for a second, then everything at once.
        let heard = call(16, 1.0, |i| {
            Some(if (250..300).contains(&i) {
                20.0 + (300 - i) as f64 * FRAME_MS
            } else {
                20.0
            })
        });
        let before = heard.worst(1.0, 4.9);
        assert!(heard.worst(6.2, 8.0) <= 480.0, "{}", heard.worst(6.2, 8.0));
        assert!(
            heard.worst(10.0, 16.0) <= before + 40.0,
            "before {before}, after {}",
            heard.worst(10.0, 16.0)
        );
    }

    #[test]
    fn uneven_packets_are_played_evenly() {
        let mut dice = dice();
        let heard = call(30, 1.0, |_| Some(20.0 + dice() * 60.0));
        assert!(heard.invented <= 15, "{}", heard.invented);
        assert!(
            heard.worst(2.0, 30.0) <= 220.0,
            "{}",
            heard.worst(2.0, 30.0)
        );
    }

    #[test]
    fn lost_packets_leave_no_gap_and_no_delay() {
        let mut dice = dice();
        let heard = call(20, 1.0, |_| (dice() > 0.05).then_some(20.0));
        assert!(
            heard.worst(1.0, 20.0) <= 130.0,
            "{}",
            heard.worst(1.0, 20.0)
        );
    }

    #[test]
    fn different_clocks_do_not_add_up() {
        for clock in [0.999, 1.001] {
            let heard = call(240, clock, |_| Some(20.0));
            // The last packets come up to 0.24 s before the end.
            let worst = heard.worst(1.0, 239.0);
            assert!(worst <= 150.0, "{clock}: {worst}");
        }
    }

    /// How much the sound with every tenth packet lost is like the whole one, there.
    fn likeness_of_lost(repair: bool) -> f64 {
        let mut encoder = Encoder::new(false).unwrap();
        // A voice that rises and falls, so that a lost piece cannot be guessed.
        let mut phase = 0.0f64;
        let mut speak = |i: usize| -> Vec<i16> {
            (0..FRAME_MONO)
                .map(|k| {
                    let t = (i * FRAME_MONO + k) as f64 / 48_000.0;
                    phase += (170.0 + 70.0 * (t * 9.0).sin()) / 48_000.0 * std::f64::consts::TAU;
                    let voice: f64 = (1..=8).map(|h| (phase * h as f64).sin() / h as f64).sum();
                    (voice * 5_000.0 * (0.6 + 0.4 * (t * 23.0).sin())) as i16
                })
                .collect()
        };
        let packets: Vec<Vec<u8>> = (0..200)
            .map(|i| encoder.encode(&speak(i)).unwrap())
            .collect();
        let lost = |i: usize| i > 20 && i.is_multiple_of(10);
        let (mut whole, mut broken) = (Decoder::new().unwrap(), Decoder::new().unwrap());
        let (mut same, mut a, mut b) = (0.0, 0.0, 0.0);
        for i in 0..packets.len() - 1 {
            let expected = whole.decode(&packets[i]).unwrap();
            if !lost(i) {
                broken.decode(&packets[i]).unwrap();
                continue;
            }
            let heard = if repair {
                broken.restore_before(&packets[i + 1])
            } else {
                broken.invent()
            };
            for (x, y) in heard.unwrap().iter().zip(&expected) {
                let (x, y) = (f64::from(*x), f64::from(*y));
                same += x * y;
                a += x * x;
                b += y * y;
            }
        }
        same / (a * b).sqrt()
    }

    #[test]
    fn a_lost_packet_comes_back_from_the_next_one() {
        let (restored, invented) = (likeness_of_lost(true), likeness_of_lost(false));
        assert!(
            restored > 0.8 && restored > invented + 0.1,
            "restored {restored}, invented {invented}"
        );
    }

    #[test]
    fn playing_faster_or_slower_makes_no_click() {
        let frame: Vec<i16> = voice(0);
        let step = |pcm: &[i16]| {
            pcm.windows(2)
                .map(|w| (i32::from(w[1]) - i32::from(w[0])).abs())
                .max()
                .unwrap()
        };
        let period = period(&frame, MAX_PERIOD).unwrap();
        let faster = leave_out_period(&frame, period);
        let slower = repeat_period(&frame, period);
        assert_eq!(faster.len(), FRAME_MONO - period);
        assert_eq!(slower.len(), FRAME_MONO + period);
        for pcm in [faster, slower] {
            assert!(step(&pcm) <= step(&frame) + step(&frame) / 4);
        }
    }
}
