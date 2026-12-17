//! Parametric equalizer. Half of its bands are meant for tuning a headphone, half for the user.

use crate::biquad::{BiquadCoeffs, GlidingBiquad};
use crate::math::db_to_linear;
use crate::smoothing::OnePoleSmoother;
use crate::Layout;

pub const EQ_BANDS: usize = 20;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum EqKind {
    #[default]
    Off = 0,
    Bell = 1,
    LowShelf = 2,
    HighShelf = 3,
}

impl EqKind {
    pub fn from_id(id: u32) -> Self {
        match id {
            1 => Self::Bell,
            2 => Self::LowShelf,
            3 => Self::HighShelf,
            _ => Self::Off,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct EqBand {
    pub kind: EqKind,
    pub freq_hz: f32,
    pub gain_db: f32,
    pub q: f32,
}

impl EqBand {
    pub fn coeffs(&self, sample_rate: f64) -> BiquadCoeffs {
        let sane = |v: f32, low: f64, high: f64, instead: f64| {
            if v.is_finite() { (v as f64).clamp(low, high) } else { instead }
        };
        let freq = sane(self.freq_hz, 10.0, 24_000.0, 1000.0);
        let gain = sane(self.gain_db, -30.0, 30.0, 0.0);
        let q = sane(self.q, 0.1, 20.0, 0.7);
        match self.kind {
            EqKind::Off => BiquadCoeffs::identity(),
            EqKind::Bell => BiquadCoeffs::peaking(sample_rate, freq, q, gain),
            EqKind::LowShelf => BiquadCoeffs::low_shelf(sample_rate, freq, q, gain),
            EqKind::HighShelf => BiquadCoeffs::high_shelf(sample_rate, freq, q, gain),
        }
    }
}

/// Combined effect of all bands on a tone of this frequency, for drawing the curve.
pub fn response_db(bands: &[EqBand], sample_rate: f64, freq_hz: f64) -> f64 {
    bands.iter().map(|b| b.coeffs(sample_rate).gain_db_at(sample_rate, freq_hz)).sum()
}

#[derive(Debug, Clone)]
pub struct Equalizer {
    sample_rate: f64,
    layout: Layout,
    bands: [GlidingBiquad; EQ_BANDS],
    preamp: OnePoleSmoother,
    active: bool,
}

impl Equalizer {
    pub fn new(sample_rate: f64, layout: Layout) -> Self {
        Self {
            sample_rate,
            layout,
            bands: [GlidingBiquad::default(); EQ_BANDS],
            preamp: OnePoleSmoother::new(1.0, 12.0, sample_rate as f32),
            active: false,
        }
    }

    /// Glides to the new settings within 20 ms.
    pub fn set(&mut self, bands: &[EqBand; EQ_BANDS], preamp_db: f32) {
        let frames = (self.sample_rate * 0.02) as u32;
        for (filter, band) in self.bands.iter_mut().zip(bands) {
            filter.glide_to(band.coeffs(self.sample_rate), frames);
        }
        let preamp_db = if preamp_db.is_finite() { preamp_db.clamp(-30.0, 12.0) } else { 0.0 };
        self.preamp.set_target(db_to_linear(preamp_db));
        self.active = true;
    }

    #[inline]
    pub fn process(&mut self, frame: &mut [f32]) {
        if !self.active {
            return;
        }
        let preamp = self.preamp.next();
        for x in frame.iter_mut() {
            *x *= preamp;
        }
        let mut busy = preamp != 1.0;
        for filter in self.bands.iter_mut().filter(|f| f.is_active()) {
            busy = true;
            filter.advance();
            for ch in self.layout.full_range() {
                frame[ch] = filter.process(ch, frame[ch]);
            }
            if !filter.is_active() {
                filter.reset();
            }
        }
        self.active = busy;
    }

    pub fn reset(&mut self) {
        self.bands.iter_mut().for_each(GlidingBiquad::reset);
    }
}
