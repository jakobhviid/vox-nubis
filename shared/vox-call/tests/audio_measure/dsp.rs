//! Signal helpers for the measurement: resampling, levels, delay, and a seeded random source.

/// Resamples with a windowed-sinc filter (Blackman window, 16 zero crossings), polyphase over the rates' ratio.
pub fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to {
        return input.to_vec();
    }
    let divisor = gcd(from, to);
    let (up, down) = ((to / divisor) as usize, (from / divisor) as usize);
    // The cutoff in cycles per input sample: below the lower of the two Nyquist frequencies, with a margin.
    let cutoff = 0.5 * (up as f64 / down as f64).min(1.0) * 0.95;
    let half_width = (16.0 / (2.0 * cutoff)).ceil() as isize;
    let kernel = |offset: f64| -> f64 {
        if offset.abs() >= half_width as f64 {
            return 0.0;
        }
        let window = {
            let position = offset / half_width as f64;
            0.42 + 0.5 * (std::f64::consts::PI * position).cos() + 0.08 * (2.0 * std::f64::consts::PI * position).cos()
        };
        let argument = 2.0 * cutoff * offset;
        let sinc = if argument == 0.0 { 1.0 } else { (std::f64::consts::PI * argument).sin() / (std::f64::consts::PI * argument) };
        2.0 * cutoff * sinc * window
    };
    // One row of taps per phase: the output at input position `index + phase / up` takes input samples
    // `index - half_width + 1 ..= index + half_width`.
    let taps: Vec<Vec<f32>> = (0..up).map(|phase| ((-half_width + 1)..=half_width).map(|tap| kernel(phase as f64 / up as f64 - tap as f64) as f32).collect()).collect();
    let length = input.len() * up / down;
    (0..length)
        .map(|output| {
            let position = output * down;
            let (index, phase) = ((position / up) as isize, position % up);
            let mut sum = 0.0f32;
            for (tap, weight) in taps[phase].iter().enumerate() {
                let source = index - half_width + 1 + tap as isize;
                if source >= 0 && (source as usize) < input.len() {
                    sum += input[source as usize] * weight;
                }
            }
            sum
        })
        .collect()
}

fn gcd(mut left: u32, mut right: u32) -> u32 {
    while right != 0 {
        (left, right) = (right, left % right);
    }
    left
}

pub fn power(samples: &[f32]) -> f64 {
    samples.iter().map(|sample| (*sample as f64).powi(2)).sum::<f64>() / samples.len().max(1) as f64
}

pub fn db(ratio: f64) -> f64 {
    10.0 * ratio.max(1e-20).log10()
}

/// Which 10 ms frames of a clean voice hold speech: those within 40 dB of the loudest (as STOI keeps them).
pub fn active_frames(clean: &[f32], frame: usize) -> Vec<bool> {
    let energies: Vec<f64> = clean.chunks(frame).map(|chunk| db(power(chunk))).collect();
    let loudest = energies.iter().cloned().fold(f64::MIN, f64::max);
    energies.iter().map(|energy| *energy > loudest - 40.0).collect()
}

/// The power of the frames that hold speech: the speech's level, without its pauses.
pub fn active_power(clean: &[f32], frame: usize) -> f64 {
    let active = active_frames(clean, frame);
    let (mut sum, mut count) = (0.0, 0usize);
    for (chunk, on) in clean.chunks(frame).zip(active) {
        if on {
            sum += chunk.iter().map(|sample| (*sample as f64).powi(2)).sum::<f64>();
            count += chunk.len();
        }
    }
    sum / count.max(1) as f64
}

/// The power of `signal` over the frames where `reference` holds speech.
pub fn power_where_active(reference: &[f32], signal: &[f32], frame: usize) -> f64 {
    let active = active_frames(reference, frame);
    let (mut sum, mut count) = (0.0, 0usize);
    for (chunk, on) in signal.chunks(frame).zip(active) {
        if on {
            sum += chunk.iter().map(|sample| (*sample as f64).powi(2)).sum::<f64>();
            count += chunk.len();
        }
    }
    sum / count.max(1) as f64
}

/// The convolution of a signal with a (long) impulse response, through one FFT, cut to the signal's length.
pub fn convolve(signal: &[f32], response: &[f32]) -> Vec<f32> {
    use rustfft::num_complex::Complex32;
    let size = (signal.len() + response.len()).next_power_of_two();
    let mut planner = rustfft::FftPlanner::<f32>::new();
    let (forward, inverse) = (planner.plan_fft_forward(size), planner.plan_fft_inverse(size));
    let spectrum = |samples: &[f32]| {
        let mut buffer: Vec<Complex32> = samples.iter().map(|sample| Complex32::new(*sample, 0.0)).collect();
        buffer.resize(size, Complex32::new(0.0, 0.0));
        forward.process(&mut buffer);
        buffer
    };
    let mut product: Vec<Complex32> = spectrum(signal).iter().zip(spectrum(response)).map(|(left, right)| left * right).collect();
    inverse.process(&mut product);
    product[..signal.len()].iter().map(|value| value.re / size as f32).collect()
}

/// How many samples `processed` lags `reference`, from 0 to `most`: the peak of their cross-correlation with the
/// phase transform (GCC-PHAT), which whitens both spectra first, so a voice's pitch period does not make a second
/// peak as high as the true one.
pub fn delay(reference: &[f32], processed: &[f32], most: usize) -> usize {
    use rustfft::num_complex::Complex32;
    let length = reference.len().min(processed.len());
    let size = (2 * length).next_power_of_two();
    let mut planner = rustfft::FftPlanner::<f32>::new();
    let (forward, inverse) = (planner.plan_fft_forward(size), planner.plan_fft_inverse(size));
    let spectrum = |samples: &[f32]| {
        let mut buffer: Vec<Complex32> = samples[..length].iter().map(|sample| Complex32::new(*sample, 0.0)).collect();
        buffer.resize(size, Complex32::new(0.0, 0.0));
        forward.process(&mut buffer);
        buffer
    };
    let mut cross: Vec<Complex32> = spectrum(reference)
        .iter()
        .zip(spectrum(processed))
        .map(|(reference, processed)| {
            let product = reference.conj() * processed;
            product / (product.norm() + 1e-12)
        })
        .collect();
    inverse.process(&mut cross);
    (0..=most.min(size - 1)).max_by(|left, right| cross[*left].re.total_cmp(&cross[*right].re)).unwrap_or(0)
}

/// A small, seeded random source (xorshift), so every run mixes the same noise.
pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// Uniform in [-1, 1).
    pub fn uniform(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 23) as f32 - 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(frequency: f32, rate: u32, seconds: f32) -> Vec<f32> {
        (0..(rate as f32 * seconds) as usize).map(|index| (index as f32 / rate as f32 * frequency * std::f32::consts::TAU).sin() * 0.5).collect()
    }

    #[test]
    fn resampling_keeps_a_tone_and_drops_what_is_above_nyquist() {
        let kept = resample(&tone(1000.0, 48_000, 1.0), 48_000, 10_000);
        assert_eq!(kept.len(), 10_000);
        let level = db(power(&kept[1000..9000]));
        assert!((level - db(0.125)).abs() < 0.2, "a 1 kHz tone keeps its level: {level}");
        let dropped = resample(&tone(7000.0, 48_000, 1.0), 48_000, 10_000);
        assert!(db(power(&dropped[1000..9000])) < -40.0, "7 kHz is above 5 kHz and is filtered out");
        let up = resample(&tone(1000.0, 44_100, 1.0), 44_100, 48_000);
        assert_eq!(up.len(), 48_000);
        assert!((db(power(&up[2000..46_000])) - db(0.125)).abs() < 0.2);
    }

    #[test]
    fn convolution_delays_and_scales() {
        let signal: Vec<f32> = (0..1000).map(|index| (index as f32 * 0.1).sin()).collect();
        let mut response = vec![0.0; 50];
        response[10] = 0.5;
        let out = convolve(&signal, &response);
        assert_eq!(out.len(), signal.len());
        assert!((out[500] - 0.5 * signal[490]).abs() < 1e-4);
    }

    #[test]
    fn delay_finds_a_shift() {
        let mut random = Random::new(3);
        let signal: Vec<f32> = (0..20_000).map(|_| random.uniform()).collect();
        let mut shifted = vec![0.0; 123];
        shifted.extend_from_slice(&signal);
        assert_eq!(delay(&signal, &shifted, 500), 123);
    }
}
