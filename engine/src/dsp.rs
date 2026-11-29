//! Small microphone effects: noise gate and compressor, on interleaved stereo i16.

pub struct MicFx {
    gate_gain: f32,
    hold: u32,
    env: f32,
    comp_gain: f32,
}

impl Default for MicFx {
    fn default() -> Self {
        MicFx { gate_gain: 1.0, hold: 0, env: 0.0, comp_gain: 1.0 }
    }
}

impl MicFx {
    /// `gate`: 0 = off, 1..=100 sets the threshold from -70 dB up to -30 dB. `comp`: gentle 3:1 compressor with make-up gain.
    pub fn process(&mut self, buf: &mut [i16], rate: u32, gate: u32, comp: bool) {
        if (gate == 0 && !comp) || buf.is_empty() {
            self.gate_gain = 1.0;
            self.comp_gain = 1.0;
            return;
        }
        let rate = rate.max(8000) as f32;
        let thr = 10f32.powf((-70.0 + 0.4 * gate as f32) / 20.0);
        let hold_len = (rate * 0.15) as u32; // keep open 150 ms after the last loud sample
        let g_attack = 1.0 - (-1.0 / (rate * 0.003)).exp();
        let g_release = 1.0 - (-1.0 / (rate * 0.06)).exp();
        let e_attack = 1.0 - (-1.0 / (rate * 0.005)).exp();
        let e_release = 1.0 - (-1.0 / (rate * 0.12)).exp();
        let c_thr = 0.125f32; // -18 dB
        let ratio = 3.0f32;
        let makeup = 1.6f32;
        for fr in buf.chunks_exact_mut(2) {
            let (l, r) = (fr[0] as f32 / 32768.0, fr[1] as f32 / 32768.0);
            let lvl = l.abs().max(r.abs());
            let mut gain = 1.0f32;
            if gate > 0 {
                if lvl > thr {
                    self.hold = hold_len;
                } else if self.hold > 0 {
                    self.hold -= 1;
                }
                let target = if self.hold > 0 { 1.0 } else { 0.0 };
                let k = if target > self.gate_gain { g_attack } else { g_release };
                self.gate_gain += (target - self.gate_gain) * k;
                gain *= self.gate_gain;
            }
            if comp {
                let k = if lvl > self.env { e_attack } else { e_release };
                self.env += (lvl - self.env) * k;
                let want = if self.env > c_thr { (c_thr * (self.env / c_thr).powf(1.0 / ratio)) / self.env } else { 1.0 };
                self.comp_gain += (want - self.comp_gain) * 0.01_f32.max(if want < self.comp_gain { e_attack } else { e_release });
                gain *= self.comp_gain * makeup;
            }
            for (o, v) in fr.iter_mut().zip([l, r]) {
                *o = (v * gain * 32768.0).clamp(-32768.0, 32767.0) as i16;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tone(amp: f32, n: usize) -> Vec<i16> {
        (0..n).flat_map(|i| { let v = ((i as f32 * 0.1).sin() * amp * 32767.0) as i16; [v, v] }).collect()
    }
    fn rms(b: &[i16]) -> f32 { (b.iter().map(|&x| (x as f32).powi(2)).sum::<f32>() / b.len() as f32).sqrt() }
    #[test]
    fn gate_silences_quiet_noise() {
        let mut fx = MicFx::default();
        let mut b = tone(0.003, 48000);
        fx.process(&mut b, 48000, 50, false);
        assert!(rms(&b[b.len() / 2..]) < 5.0);
    }
    #[test]
    fn gate_passes_speech() {
        let mut fx = MicFx::default();
        let mut b = tone(0.3, 48000);
        let before = rms(&b);
        fx.process(&mut b, 48000, 50, false);
        assert!(rms(&b[b.len() / 2..]) > before * 0.9);
    }
    #[test]
    fn compressor_narrows_range() {
        let mut fx = MicFx::default();
        let mut loud = tone(0.9, 96000);
        let mut quiet = tone(0.05, 96000);
        let (l0, q0) = (rms(&loud), rms(&quiet));
        fx.process(&mut loud, 48000, 0, true);
        let mut fx2 = MicFx::default();
        fx2.process(&mut quiet, 48000, 0, true);
        assert!(rms(&loud) / rms(&quiet) < l0 / q0);
    }
    #[test]
    fn off_is_identity() {
        let mut fx = MicFx::default();
        let mut b = tone(0.5, 1000);
        let c = b.clone();
        fx.process(&mut b, 48000, 0, false);
        assert_eq!(b, c);
    }
}
