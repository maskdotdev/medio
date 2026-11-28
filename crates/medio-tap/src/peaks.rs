//! Waveform peaks: the loudest sample in each short slice of a recording.

/// Peak slices per second of audio. 50 is fine enough to draw a live scope
/// and small enough to keep a whole hour (180 000 floats) in memory.
pub const PEAKS_PER_SECOND: f64 = 50.0;

/// Folds interleaved stereo frames into one peak per slice.
#[derive(Debug, Clone)]
pub struct PeakAccumulator {
    frames_per_peak: usize,
    count: usize,
    current: f32,
}

impl PeakAccumulator {
    pub fn new(sample_rate: f64) -> Self {
        let frames_per_peak = (sample_rate / PEAKS_PER_SECOND).round().max(1.0) as usize;
        Self { frames_per_peak, count: 0, current: 0.0 }
    }

    /// Feeds interleaved stereo samples and appends every completed peak.
    pub fn push_stereo(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        for frame in samples.as_chunks::<2>().0 {
            let level = frame[0].abs().max(frame[1].abs());
            if level > self.current {
                self.current = level;
            }
            self.count += 1;
            if self.count == self.frames_per_peak {
                out.push(self.current.min(1.0));
                self.count = 0;
                self.current = 0.0;
            }
        }
    }

    /// Emits the partial slice at the end of a recording, if any.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        if self.count > 0 {
            out.push(self.current.min(1.0));
            self.count = 0;
            self.current = 0.0;
        }
    }
}

/// Max-pools `peaks` into exactly `n` bars (fewer when there is less data).
pub fn downsample(peaks: &[f32], n: usize) -> Vec<f32> {
    if n == 0 || peaks.is_empty() {
        return Vec::new();
    }
    if peaks.len() <= n {
        return peaks.to_vec();
    }
    (0..n)
        .map(|i| {
            let start = i * peaks.len() / n;
            let end = ((i + 1) * peaks.len() / n).max(start + 1);
            peaks[start..end].iter().copied().fold(0.0, f32::max)
        })
        .collect()
}

/// Maps a linear amplitude to a 0..1 display height on a decibel scale,
/// so quiet passages stay visible instead of collapsing onto the axis.
pub fn display_level(amplitude: f32) -> f32 {
    const FLOOR_DB: f32 = -54.0;
    if amplitude <= 0.0 {
        return 0.0;
    }
    let db = 20.0 * amplitude.log10();
    ((db - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_peak_per_slice_of_frames() {
        let mut acc = PeakAccumulator::new(100.0); // 2 frames per peak
        let mut out = Vec::new();
        acc.push_stereo(&[0.1, -0.5, 0.2, 0.0, 0.3, 0.3], &mut out);
        assert_eq!(out, vec![0.5]);
        acc.finish(&mut out);
        assert_eq!(out, vec![0.5, 0.3]);
    }

    #[test]
    fn downsample_keeps_the_loudest_sample() {
        let peaks = [0.1, 0.9, 0.2, 0.3, 0.8, 0.1];
        assert_eq!(downsample(&peaks, 3), vec![0.9, 0.3, 0.8]);
        assert_eq!(downsample(&peaks, 10), peaks.to_vec());
        assert!(downsample(&[], 4).is_empty());
    }

    #[test]
    fn display_level_is_logarithmic() {
        assert_eq!(display_level(0.0), 0.0);
        assert!((display_level(1.0) - 1.0).abs() < 1e-6);
        let quiet = display_level(0.01); // -40 dBFS
        assert!(quiet > 0.2 && quiet < 0.3, "{quiet}");
    }
}
