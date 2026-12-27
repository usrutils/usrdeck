// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Turns sound into the heights of bars. The last moment of the sound is all it remembers.

use std::f32::consts::PI;
use std::time::Duration;

pub const BANDS: usize = 48;
pub type Bands = [f32; BANDS];

/// About 85 ms, which is enough to tell deep tones apart.
const SAMPLES: usize = 4096;
const LOWEST: f32 = 45.0;
const HIGHEST: f32 = 14_000.0;
/// From the bottom to the top, in dB.
const RANGE: f32 = 40.0;
/// Music has less energy in high tones. This lets them stand as high as the deep ones.
const TILT: f32 = 4.0;
/// Quiet music fills the bars too, but noise does not.
const QUIETEST: f32 = -42.0;
/// How fast bars fall, in heights for each second.
const FALL: f32 = 1.9;

pub struct Spectrum {
    rate: f32,
    /// A ring, `at` is the oldest sample.
    samples: Vec<f32>,
    at: usize,
    window: Vec<f32>,
    /// The loudest band of the last seconds, in dB. It is the top.
    top: f32,
    pub bands: Bands,
}

impl Spectrum {
    pub fn new(rate: u32) -> Self {
        let window = (0..SAMPLES).map(|at| {
            let angle = 2.0 * PI * at as f32 / SAMPLES as f32;
            0.5 - 0.5 * angle.cos()
        });
        Self {
            rate: rate.max(8000) as f32,
            samples: vec![0.0; SAMPLES],
            at: 0,
            window: window.collect(),
            top: QUIETEST,
            bands: [0.0; BANDS],
        }
    }

    pub fn push(&mut self, samples: impl Iterator<Item = f32>) {
        for sample in samples {
            self.samples[self.at] = if sample.is_finite() { sample } else { 0.0 };
            self.at = (self.at + 1) % SAMPLES;
        }
    }

    /// Without sound the bars only fall.
    pub fn step(&mut self, passed: Duration, has_sound: bool) {
        let passed = passed.as_secs_f32().min(1.0);
        let new = if has_sound {
            self.heights(passed)
        } else {
            [0.0; BANDS]
        };
        for (shown, new) in self.bands.iter_mut().zip(new) {
            *shown = if new > *shown {
                // Up at once, but not quite, so single peaks do not flicker.
                *shown + (new - *shown) * (1.0 - (-passed * 45.0).exp())
            } else {
                new.max(*shown - FALL * passed)
            };
        }
    }

    fn heights(&mut self, passed: f32) -> Bands {
        let (old, new) = self.samples.split_at(self.at);
        let ordered = new.iter().chain(old).zip(&self.window);
        let mut parts: Vec<(f32, f32)> = ordered.map(|(a, b)| (a * b, 0.0)).collect();
        transform(&mut parts);
        // A sine of full volume is 1, because the window takes half of it away.
        let power = |bin: usize| {
            let (a, b) = parts[bin.min(SAMPLES / 2)];
            (a * a + b * b) * (4.0 / SAMPLES as f32).powi(2)
        };
        let highest = HIGHEST.min(self.rate * 0.45);
        let edge = |band: usize| {
            let frequency = LOWEST * (highest / LOWEST).powf(band as f32 / BANDS as f32);
            frequency * SAMPLES as f32 / self.rate
        };
        let mut loud = [0.0; BANDS];
        for (band, loud) in loud.iter_mut().enumerate() {
            let (from, to) = (edge(band), edge(band + 1));
            let strongest = if to - from < 1.5 {
                // Deep bands are narrower than what is measured, so they lie between two values.
                let middle = (from + to) / 2.0;
                let part = middle.fract();
                power(middle as usize) * (1.0 - part) + power(middle as usize + 1) * part
            } else {
                let bins = from.round() as usize..to.round() as usize;
                bins.map(power).fold(0.0, f32::max)
            };
            let octaves = (edge(band) / edge(0)).log2();
            *loud = 10.0 * strongest.max(1e-12).log10() + TILT * octaves;
        }
        let loudest = loud.iter().copied().fold(QUIETEST, f32::max);
        self.top = loudest.max(self.top - 4.0 * passed);
        loud.map(|loud| ((loud - self.top) / RANGE + 1.0).clamp(0.0, 1.0))
    }
}

/// The fast Fourier transform, for lengths that are a power of two.
fn transform(parts: &mut [(f32, f32)]) {
    let length = parts.len();
    let bits = length.trailing_zeros();
    for at in 0..length {
        let other = at.reverse_bits() >> (usize::BITS - bits);
        if at < other {
            parts.swap(at, other);
        }
    }
    let mut half = 1;
    while half < length {
        let turns: Vec<(f32, f32)> = (0..half)
            .map(|at| (-PI * at as f32 / half as f32).sin_cos())
            .collect();
        for block in parts.chunks_exact_mut(half * 2) {
            let (low, high) = block.split_at_mut(half);
            for ((low, high), (sin, cos)) in low.iter_mut().zip(high).zip(&turns) {
                let turned = (high.0 * cos - high.1 * sin, high.0 * sin + high.1 * cos);
                *high = (low.0 - turned.0, low.1 - turned.1);
                *low = (low.0 + turned.0, low.1 + turned.1);
            }
        }
        half *= 2;
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    const RATE: u32 = 48_000;
    const FRAME: Duration = Duration::from_millis(40);

    fn tone(frequency: f32, volume: f32) -> impl Iterator<Item = f32> {
        let step = 2.0 * PI * frequency / RATE as f32;
        (0..SAMPLES).map(move |at| (at as f32 * step).sin() * volume)
    }

    /// Something like music: a beat, a chord and some noise.
    pub fn music() -> Spectrum {
        let mut spectrum = Spectrum::new(RATE);
        let mut noise = 1_u32;
        let mut samples = vec![0.0; SAMPLES];
        for (frequency, volume) in [
            (55.0, 0.5),
            (110.0, 0.35),
            (220.0, 0.2),
            (277.0, 0.15),
            (330.0, 0.12),
            (660.0, 0.06),
            (1320.0, 0.03),
            (2900.0, 0.015),
        ] {
            for (sample, tone) in samples.iter_mut().zip(tone(frequency, volume)) {
                *sample += tone;
            }
        }
        for sample in &mut samples {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *sample += (noise as f32 / u32::MAX as f32 - 0.5) * 0.02;
        }
        spectrum.push(samples.into_iter());
        for _ in 0..5 {
            spectrum.step(FRAME, true);
        }
        spectrum
    }

    #[test]
    fn a_tone_is_one_peak_at_its_place() {
        for (frequency, expected) in [(60.0, 2), (440.0, 19), (1000.0, 25), (10_000.0, 45)] {
            // The volume of the player makes no difference.
            for volume in [1.0, 0.05] {
                let mut spectrum = Spectrum::new(RATE);
                spectrum.push(tone(frequency, volume));
                (0..5).for_each(|_| spectrum.step(FRAME, true));
                let bands = spectrum.bands;
                let peak = (0..BANDS).max_by(|a, b| bands[*a].total_cmp(&bands[*b]));
                let peak = peak.unwrap();
                assert!(peak.abs_diff(expected) <= 1, "{frequency}: {peak}");
                assert!(bands[peak] > 0.95);
                let far = (0..BANDS).filter(|at| at.abs_diff(peak) > 6);
                assert!(far.into_iter().all(|at| bands[at] < 0.3), "{bands:?}");
            }
        }
    }

    #[test]
    fn bars_rise_quickly_and_fall_softly() {
        let mut spectrum = Spectrum::new(RATE);
        spectrum.push(tone(1000.0, 0.5));
        spectrum.step(FRAME, true);
        let highest = |spectrum: &Spectrum| spectrum.bands.iter().copied().fold(0.0, f32::max);
        assert!(highest(&spectrum) > 0.8);
        spectrum.step(FRAME, false);
        assert!(highest(&spectrum) > 0.7);
        (0..20).for_each(|_| spectrum.step(FRAME, false));
        assert_eq!(highest(&spectrum), 0.0);
    }

    #[test]
    fn silence_and_noise_stay_down() {
        let mut spectrum = Spectrum::new(RATE);
        spectrum.push(tone(1000.0, 0.000_01));
        (0..5).for_each(|_| spectrum.step(FRAME, true));
        assert!(spectrum.bands.iter().all(|band| *band < 0.1));
        spectrum.push([f32::NAN, f32::INFINITY].into_iter());
        spectrum.step(FRAME, true);
        assert!(spectrum.bands.iter().all(|band| band.is_finite()));
    }
}
