//! The compressed pictures of a webcam: one JPEG after the other. Only the kind that webcams make,
//! with one pass and all colours together. A damaged picture gives nothing: the next one is near.

use std::sync::OnceLock;

use nemo_core::video::CameraFrame;

/// More than any webcam gives.
const MAX_PIXELS: usize = 4096 * 4096;

/// What a place in the file holds, from the slow changes of a block to the quick ones.
const ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// How many codes there are of each length, and what they stand for.
type Standard = ([u8; 16], &'static [u8]);

// Many webcams leave these out, to send less. They are in annex K.3 of the standard.
const DC_LIGHT: Standard = (
    [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0],
    &[
        0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b,
    ],
);

const AC_LIGHT: Standard = (
    [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 125],
    &[
        0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61,
        0x07, 0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52,
        0xd1, 0xf0, 0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25,
        0x26, 0x27, 0x28, 0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45,
        0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64,
        0x65, 0x66, 0x67, 0x68, 0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83,
        0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99,
        0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6,
        0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3,
        0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8,
        0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa,
    ],
);

const DC_COLOUR: Standard = (
    [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0],
    &[
        0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b,
    ],
);

const AC_COLOUR: Standard = (
    [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 119],
    &[
        0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61,
        0x71, 0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xa1, 0xb1, 0xc1, 0x09, 0x23, 0x33,
        0x52, 0xf0, 0x15, 0x62, 0x72, 0xd1, 0x0a, 0x16, 0x24, 0x34, 0xe1, 0x25, 0xf1, 0x17, 0x18,
        0x19, 0x1a, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44,
        0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63,
        0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a,
        0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97,
        0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4,
        0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca,
        0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7,
        0xe8, 0xe9, 0xea, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa,
    ],
);

/// The planes of a picture, each with whole blocks.
pub(crate) struct Jpeg {
    width: u32,
    height: u32,
    /// How many pixels share a colour, across and down.
    share: (usize, usize),
    /// Brightness, and two colours unless the picture is grey.
    planes: Vec<Plane>,
}

struct Plane {
    data: Vec<u8>,
    stride: usize,
}

impl Jpeg {
    pub(crate) fn read(data: &[u8]) -> Option<Jpeg> {
        Reader::default().read(data)
    }

    /// As a camera gives it that does not compress: with colours of half the size.
    pub(crate) fn with_frame<R>(&self, give: impl FnOnce(&CameraFrame<'_>) -> R) -> R {
        let grey;
        let (u, v, colour_stride) = match &self.planes[..] {
            [_, u, v] => (&u.data[..], &v.data[..], u.stride),
            _ => {
                grey = vec![128; self.planes[0].data.len()];
                (&grey[..], &grey[..], self.planes[0].stride)
            }
        };
        give(&CameraFrame {
            width: self.width,
            height: self.height,
            y: &self.planes[0].data,
            u,
            v,
            y_stride: self.planes[0].stride,
            uv_stride: colour_stride * (2 / self.share.1),
            uv_step: 2 / self.share.0,
            turn: 0,
        })
    }
}

/// From the code of a value to the value.
struct Codes {
    /// For the first nine bits: the length of the code and the value. 0 if the code is longer.
    quick: [u16; 512],
    /// For each length the first 16 bits that are too high for it.
    end: [u32; 17],
    /// What to add to a code of this length to find its value.
    shift: [i32; 17],
    values: Vec<u8>,
}

impl Codes {
    fn new(counts: &[u8; 16], values: &[u8]) -> Option<Codes> {
        let mut codes =
            Codes { quick: [0; 512], end: [0; 17], shift: [0; 17], values: values.to_vec() };
        let (mut code, mut at) = (0u32, 0usize);
        for (length, &count) in (1..=16u32).zip(counts) {
            codes.shift[length as usize] = at as i32 - code as i32;
            for &value in values.get(at..at + usize::from(count))? {
                if code >> length != 0 {
                    return None;
                }
                if length <= 9 {
                    let first = (code << (9 - length)) as usize;
                    codes.quick[first..first + (1 << (9 - length))]
                        .fill((length as u16) << 8 | u16::from(value));
                }
                code += 1;
            }
            at += usize::from(count);
            codes.end[length as usize] = code << (16 - length);
            code <<= 1;
        }
        Some(codes)
    }

    fn standard((counts, values): &Standard) -> Codes {
        Codes::new(counts, values).expect("they are complete")
    }

    fn next(&self, bits: &mut Bits<'_>) -> Option<u8> {
        let ahead = bits.ahead();
        let quick = self.quick[(ahead >> 7) as usize];
        if quick != 0 {
            bits.skip(u32::from(quick >> 8))?;
            return Some(quick as u8);
        }
        let length = (10..=16).find(|&length| ahead < self.end[length])?;
        bits.skip(length as u32)?;
        let place = (ahead >> (16 - length)) as i32 + self.shift[length];
        self.values.get(usize::try_from(place).ok()?).copied()
    }
}

/// The compressed part, up to the next marker.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    held: u64,
    count: u32,
}

impl Bits<'_> {
    fn fill(&mut self) {
        while self.count <= 56 {
            let Some(&byte) = self.data.get(self.at) else { return };
            // A zero after 255 only says that this is no marker.
            if byte == 0xff && self.data.get(self.at + 1) != Some(&0) {
                return;
            }
            self.at += if byte == 0xff { 2 } else { 1 };
            self.held = self.held << 8 | u64::from(byte);
            self.count += 8;
        }
    }

    /// The next 16 bits, with zeros after the last one.
    fn ahead(&mut self) -> u32 {
        if self.count < 16 {
            self.fill();
        }
        let bits = match self.count {
            0..=15 => self.held << (16 - self.count),
            _ => self.held >> (self.count - 16),
        };
        (bits & 0xffff) as u32
    }

    fn skip(&mut self, bits: u32) -> Option<()> {
        self.count = self.count.checked_sub(bits)?;
        Some(())
    }

    /// A number of this many bits. The lower half of them stands for the negative ones.
    fn number(&mut self, bits: u32) -> Option<i32> {
        if bits == 0 {
            return Some(0);
        }
        let value = (self.ahead() >> 16u32.checked_sub(bits)?) as i32;
        self.skip(bits)?;
        Some(if value >> (bits - 1) == 0 { value - (1 << bits) + 1 } else { value })
    }

    /// Goes on after the next marker for a new start.
    fn restart(&mut self) -> Option<()> {
        (self.held, self.count) = (0, 0);
        let rest = self.data.get(self.at..)?;
        let marker = |two: &[u8]| two[0] == 0xff && (0xd0..=0xd7).contains(&two[1]);
        self.at += rest.windows(2).position(marker)? + 2;
        Some(())
    }
}

struct Part {
    id: u8,
    /// Blocks across and down that belong together.
    blocks: (usize, usize),
    steps: usize,
    plane: Plane,
}

#[derive(Default)]
struct Reader {
    size: (usize, usize),
    parts: Vec<Part>,
    /// By how much the values were made smaller.
    steps: [Option<[f32; 64]>; 4],
    /// For the average of a block, and for the rest.
    first: [Option<Codes>; 4],
    other: [Option<Codes>; 4],
    restart: usize,
}

impl Reader {
    fn read(mut self, data: &[u8]) -> Option<Jpeg> {
        let mut at = 2;
        if data.get(..2)? != [0xff, 0xd8] {
            return None;
        }
        loop {
            let marker = *data.get(at + 1)?;
            if data[at] != 0xff {
                return None;
            }
            if marker == 0xff {
                at += 1;
                continue;
            }
            let length = usize::from(u16::from_be_bytes(*data.get(at + 2..)?.first_chunk()?));
            let part = data.get(at + 4..at + 2 + length)?;
            at += 2 + length;
            match marker {
                0xc0 | 0xc1 => self.read_size(part)?,
                0xc4 => self.read_codes(part)?,
                0xdb => self.read_steps(part)?,
                0xdd => self.restart = u16::from_be_bytes(*part.first_chunk()?).into(),
                0xda => {
                    self.read_picture(part, data.get(at..)?)?;
                    return self.finish();
                }
                // Another way to compress, or the end.
                0xc2..=0xcf | 0xd9 => return None,
                _ => {}
            }
        }
    }

    fn read_size(&mut self, part: &[u8]) -> Option<()> {
        let [8, h1, h0, w1, w0, count, parts @ ..] = part else { return None };
        let height = usize::from(u16::from_be_bytes([*h1, *h0]));
        let width = usize::from(u16::from_be_bytes([*w1, *w0]));
        let count = usize::from(*count);
        if width < 2 || height < 2 || width * height > MAX_PIXELS || !matches!(count, 1 | 3) {
            return None;
        }
        self.size = (width, height);
        self.parts.clear();
        for part in parts.get(..count * 3)?.chunks_exact(3) {
            // One alone has nothing to go together with.
            let blocks = match count {
                1 => (1, 1),
                _ => (usize::from(part[1] >> 4), usize::from(part[1] & 15)),
            };
            let steps = usize::from(part[2]);
            let plane = Plane { data: Vec::new(), stride: 0 };
            self.parts.push(Part { id: part[0], blocks, steps, plane });
        }
        let most = self.parts[0].blocks;
        let usual = matches!(most, (1 | 2, 1 | 2));
        if !usual || self.parts[1..].iter().any(|part| part.blocks != (1, 1)) {
            return None;
        }
        let across = width.div_ceil(8 * most.0);
        let down = height.div_ceil(8 * most.1);
        for part in &mut self.parts {
            let stride = across * part.blocks.0 * 8;
            part.plane = Plane { data: vec![0; stride * down * part.blocks.1 * 8], stride };
        }
        Some(())
    }

    fn read_codes(&mut self, mut part: &[u8]) -> Option<()> {
        while let Some((&kind, rest)) = part.split_first() {
            let counts: &[u8; 16] = rest.first_chunk()?;
            let many = counts.iter().map(|&count| usize::from(count)).sum::<usize>();
            let values = rest.get(16..16 + many)?;
            let codes = Codes::new(counts, values)?;
            let all = if kind >> 4 == 0 { &mut self.first } else { &mut self.other };
            *all.get_mut(usize::from(kind & 15))? = Some(codes);
            part = &rest[16 + many..];
        }
        Some(())
    }

    fn read_steps(&mut self, mut part: &[u8]) -> Option<()> {
        while let Some((&kind, rest)) = part.split_first() {
            let bytes = if kind >> 4 == 0 { 1 } else { 2 };
            let mut steps = [0.0; 64];
            for (step, value) in steps.iter_mut().zip(rest.get(..64 * bytes)?.chunks_exact(bytes)) {
                *step = value.iter().fold(0.0, |all, &byte| all * 256.0 + f32::from(byte));
            }
            *self.steps.get_mut(usize::from(kind & 15))? = Some(steps);
            part = &rest[64 * bytes..];
        }
        Some(())
    }

    fn read_picture(&mut self, part: &[u8], data: &[u8]) -> Option<()> {
        static STANDARD: OnceLock<[[Codes; 2]; 2]> = OnceLock::new();
        let standard = STANDARD.get_or_init(|| {
            [[&DC_LIGHT, &DC_COLOUR], [&AC_LIGHT, &AC_COLOUR]]
                .map(|kind| kind.map(Codes::standard))
        });
        if self.parts.is_empty() || usize::from(*part.first()?) != self.parts.len() {
            return None;
        }
        let mut tables = Vec::new();
        for (ours, theirs) in self.parts.iter().zip(part.get(1..)?.chunks_exact(2)) {
            if ours.id != theirs[0] {
                return None;
            }
            let (first, other) = (usize::from(theirs[1] >> 4), usize::from(theirs[1] & 15));
            let first = self.first.get(first)?.as_ref().or(standard[0].get(first))?;
            let other = self.other.get(other)?.as_ref().or(standard[1].get(other))?;
            tables.push((first, other, self.steps.get(ours.steps)?.as_ref()?));
        }
        if tables.len() != self.parts.len() {
            return None;
        }

        let mut bits = Bits { data, at: 0, held: 0, count: 0 };
        let mut averages = [0i32; 3];
        let most = self.parts[0].blocks;
        let across = self.size.0.div_ceil(8 * most.0);
        let down = self.size.1.div_ceil(8 * most.1);
        for group in 0..across * down {
            if self.restart != 0 && group != 0 && group % self.restart == 0 {
                bits.restart()?;
                averages = [0; 3];
            }
            for ((part, table), average) in self.parts.iter_mut().zip(&tables).zip(&mut averages) {
                for block in 0..part.blocks.0 * part.blocks.1 {
                    let x = group % across * part.blocks.0 + block % part.blocks.0;
                    let y = group / across * part.blocks.1 + block / part.blocks.0;
                    let values = read_block(&mut bits, *table, average)?;
                    let stride = part.plane.stride;
                    draw(&values, &mut part.plane.data[y * 8 * stride + x * 8..], stride);
                }
            }
        }
        Some(())
    }

    fn finish(self) -> Option<Jpeg> {
        Some(Jpeg {
            width: self.size.0 as u32,
            height: self.size.1 as u32,
            share: self.parts.first()?.blocks,
            planes: self.parts.into_iter().map(|part| part.plane).collect(),
        })
    }
}

/// What a block is made of: row by row, and a bit for each row that has anything.
struct Block {
    values: [f32; 64],
    rows: u8,
    /// It is one even patch.
    even: bool,
}

fn read_block(
    bits: &mut Bits<'_>,
    (first, other, steps): (&Codes, &Codes, &[f32; 64]),
    average: &mut i32,
) -> Option<Block> {
    let mut block = Block { values: [0.0; 64], rows: 1, even: true };
    let length = first.next(bits)?;
    *average = average.wrapping_add(bits.number(length.into())?);
    block.values[0] = *average as f32 * steps[0];
    let mut at = 1;
    while at < 64 {
        let code = other.next(bits)?;
        let (zeros, length) = (usize::from(code >> 4), u32::from(code & 15));
        if length == 0 {
            if zeros != 15 {
                break;
            }
            at += 16;
            continue;
        }
        at += zeros;
        let place = usize::from(*ZIGZAG.get(at)?);
        block.values[place] = bits.number(length)? as f32 * steps[at];
        block.rows |= 1 << (place / 8);
        block.even = false;
        at += 1;
    }
    Some(block)
}

/// Adds up the waves that a block is made of.
fn draw(block: &Block, to: &mut [u8], stride: usize) {
    /// The height of each of the eight waves at each of the eight pixels.
    static WAVES: OnceLock<[[f32; 8]; 8]> = OnceLock::new();
    let waves = WAVES.get_or_init(|| {
        let wave = |u: usize, x: usize| {
            let turn = (2 * x + 1) as f64 * u as f64 * std::f64::consts::PI / 16.0;
            turn.cos() / if u == 0 { 8f64.sqrt() } else { 2.0 }
        };
        std::array::from_fn(|u| std::array::from_fn(|x| wave(u, x) as f32))
    });
    // Rounded, and never out of range: that is how this turns a number into a byte.
    let pixel = |value: f32| (value + 128.5) as u8;
    if block.even {
        let value = pixel(block.values[0] / 8.0);
        to.chunks_mut(stride).take(8).for_each(|line| line[..8].fill(value));
        return;
    }
    let mut sum = [[0f32; 8]; 8];
    for (v, row) in block.values.chunks_exact(8).enumerate() {
        if block.rows & 1 << v == 0 {
            continue;
        }
        let mut line = [0f32; 8];
        for (value, wave) in row.iter().zip(waves) {
            if *value != 0.0 {
                (0..8).for_each(|x| line[x] += value * wave[x]);
            }
        }
        for (y, sum) in sum.iter_mut().enumerate() {
            (0..8).for_each(|x| sum[x] += line[x] * waves[v][y]);
        }
    }
    for (line, sum) in to.chunks_mut(stride).zip(&sum) {
        line[..8].iter_mut().zip(sum).for_each(|(to, &value)| *to = pixel(value));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made with Java's own encoder, all of the same picture.
    const PICTURES: [&[u8]; 4] = [
        include_bytes!("../tests/pictures/colour-1x1.jpg"),
        include_bytes!("../tests/pictures/colour-2x1.jpg"),
        include_bytes!("../tests/pictures/colour-2x2.jpg"),
        include_bytes!("../tests/pictures/starts-anew.jpg"),
    ];

    /// The picture that was compressed, in brightness and colours.
    fn original(x: usize, y: usize) -> [f32; 3] {
        let (red, green) = ((x * 255 / 39) as f32, (y * 255 / 23) as f32);
        let wave = 120.0 * (x as f32 * 0.07).sin() * (y as f32 * 0.05).cos();
        let blue = (127.0 + wave).trunc();
        [
            0.299 * red + 0.587 * green + 0.114 * blue,
            128.0 - 0.1687 * red - 0.3313 * green + 0.5 * blue,
            128.0 + 0.5 * red - 0.4187 * green - 0.0813 * blue,
        ]
    }

    fn check(jpeg: &Jpeg) {
        jpeg.with_frame(|frame| {
            assert_eq!((frame.width, frame.height), (40, 24));
            let mut off = [0f32; 3];
            for (x, y) in (0..24).flat_map(|y| (0..40).map(move |x| (x, y))) {
                let colour = y / 2 * frame.uv_stride + x / 2 * frame.uv_step;
                let seen = [frame.y[y * frame.y_stride + x], frame.u[colour], frame.v[colour]];
                for ((off, seen), should) in off.iter_mut().zip(seen).zip(original(x, y)) {
                    *off += (f32::from(seen) - should).abs() / 960.0;
                }
            }
            assert!(off.iter().all(|&off| off < 4.0), "too far off: {off:?}");
        });
    }

    #[test]
    fn every_way_to_share_colours_gives_the_picture() {
        for picture in PICTURES {
            check(&Jpeg::read(picture).unwrap());
        }
    }

    /// The picture without one kind of its parts.
    fn without(picture: &[u8], kind: u8) -> Vec<u8> {
        let (mut out, mut at) = (picture[..2].to_vec(), 2);
        while picture[at + 1] != 0xda {
            let end = at + 2 + usize::from(picture[at + 2]) * 256 + usize::from(picture[at + 3]);
            if picture[at + 1] != kind {
                out.extend_from_slice(&picture[at..end]);
            }
            at = end;
        }
        out.extend_from_slice(&picture[at..]);
        out
    }

    #[test]
    fn a_webcam_may_leave_out_the_usual_codes() {
        for picture in PICTURES {
            let short = without(picture, 0xc4);
            assert!(short.len() + 400 < picture.len());
            check(&Jpeg::read(&short).unwrap());
        }
    }

    #[test]
    fn a_damaged_picture_is_no_picture_and_does_no_harm() {
        for picture in PICTURES {
            for end in 0..picture.len() - 8 {
                assert!(Jpeg::read(&picture[..end]).is_none(), "cut off at {end}");
            }
            for at in 0..picture.len() {
                for change in [0x01, 0x10, 0x80, 0xff] {
                    let mut broken = picture.to_vec();
                    broken[at] ^= change;
                    if let Some(jpeg) = Jpeg::read(&broken) {
                        jpeg.with_frame(|frame| frame.upright());
                    }
                }
            }
        }
    }
}
