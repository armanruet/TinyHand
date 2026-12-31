/// Lightweight stateful resampler converting arbitrary input sample rates
/// (e.g. 44.1 kHz, 48 kHz, 96 kHz) to 16 kHz mono f32 for `tinyasr`.
///
/// Includes a 2nd-order Butterworth low-pass anti-aliasing filter at ~7.2 kHz
/// when downsampling so voice harmonics above Nyquist don't fold back.
pub struct Resampler16k {
    in_rate: f64,
    step: f64,
    pos: f64,
    prev: f32,
    has_prev: bool,
    // Biquad LPF state (used only when in_rate > 18_000)
    use_lpf: bool,
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Resampler16k {
    pub const TARGET_RATE: u32 = 16_000;

    pub fn new(in_rate: u32) -> Self {
        let in_rate_f = in_rate.max(8_000) as f64;
        let step = in_rate_f / Self::TARGET_RATE as f64;
        let use_lpf = in_rate > 18_000;

        let (b0, b1, b2, a1, a2) = if use_lpf {
            // 2nd-order Butterworth LPF at 7200 Hz
            let fc = 7200.0_f64;
            let w0 = 2.0 * std::f64::consts::PI * fc / in_rate_f;
            let cos_w0 = w0.cos();
            let alpha = w0.sin() / std::f64::consts::SQRT_2;
            let a0 = 1.0 + alpha;
            let b0 = ((1.0 - cos_w0) * 0.5 / a0) as f32;
            let b1 = ((1.0 - cos_w0) / a0) as f32;
            let b2 = b0;
            let a1 = ((-2.0 * cos_w0) / a0) as f32;
            let a2 = ((1.0 - alpha) / a0) as f32;
            (b0, b1, b2, a1, a2)
        } else {
            (1.0, 0.0, 0.0, 0.0, 0.0)
        };

        Self {
            in_rate: in_rate_f,
            step,
            pos: 0.0,
            prev: 0.0,
            has_prev: false,
            use_lpf,
            b0,
            b1,
            b2,
            a1,
            a2,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    #[inline]
    fn filter_sample(&mut self, x: f32) -> f32 {
        if !self.use_lpf {
            return x;
        }
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2
            - self.a1 * self.y1
            - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }

    /// Resamples `input` samples into `out` (appending 16 kHz mono f32 samples).
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if input.is_empty() {
            return;
        }
        if (self.in_rate - Self::TARGET_RATE as f64).abs() < 1.0 {
            out.extend_from_slice(input);
            return;
        }

        for &raw in input {
            let cur = self.filter_sample(raw);
            if !self.has_prev {
                self.prev = cur;
                self.has_prev = true;
                self.pos = 0.0;
                continue;
            }
            while self.pos < 1.0 {
                let t = self.pos as f32;
                let sample = self.prev + (cur - self.prev) * t;
                out.push(sample.clamp(-1.0, 1.0));
                self.pos += self.step;
            }
            self.pos -= 1.0;
            self.prev = cur;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resamples_48k_to_16k_length() {
        let mut r = Resampler16k::new(48_000);
        let input = vec![0.25f32; 48_000];
        let mut out = Vec::new();
        r.process(&input, &mut out);
        assert!((out.len() as i32 - 16_000).abs() <= 2);
    }
}
