//! Static waveforms for saved recordings, drawn as one shape at the width
//! they are laid out at.

use rune::{Color, El, Shape, canvas_with};
use std::sync::Arc;

/// Max-pools 0..1 heights into `n` bars, stretching short inputs.
fn pool(levels: &[f32], n: usize) -> Vec<f32> {
    if levels.is_empty() || n == 0 {
        return vec![0.0; n];
    }
    (0..n)
        .map(|i| {
            let start = i * levels.len() / n;
            let end = ((i + 1) * levels.len() / n).max(start + 1).min(levels.len());
            levels[start..end].iter().copied().fold(0.0, f32::max)
        })
        .collect()
}

pub struct Wave {
    pub levels: Arc<[f32]>,
    pub color: Color,
    pub pitch: f32,
    pub bar: f32,
    /// Bars left of this fraction take the played colour.
    pub played: Option<(f32, Color)>,
    pub playhead: Option<Color>,
}

impl Wave {
    pub fn new(levels: Arc<[f32]>, color: Color) -> Wave {
        Wave { levels, color, pitch: 3.0, bar: 2.0, played: None, playhead: None }
    }

    pub fn pitch(mut self, pitch: f32, bar: f32) -> Wave {
        self.pitch = pitch;
        self.bar = bar;
        self
    }

    pub fn played(mut self, fraction: f32, color: Color, playhead: Option<Color>) -> Wave {
        self.played = Some((fraction.clamp(0.0, 1.0), color));
        self.playhead = playhead;
        self
    }

    pub fn build(self) -> El {
        let Wave { levels, color, pitch, bar, played, playhead } = self;
        canvas_with(move |[w, h], _| {
            let n = (w / pitch).floor().max(1.0) as usize;
            let left = (w - n as f32 * pitch + (pitch - bar)) / 2.0;
            let mut shape = Shape::new();
            for (i, v) in pool(&levels, n).into_iter().enumerate() {
                let bh = (v * h).max(1.5);
                let x = left + i as f32 * pitch;
                let c = match played {
                    Some((f, pc)) if (x + bar / 2.0) / w < f => pc,
                    _ => color,
                };
                shape = shape.rounded_rect([x, (h - bh) / 2.0, bar, bh], bar / 2.0, c);
            }
            if let (Some((f, _)), Some(pc)) = (played, playhead) {
                shape = shape.rounded_rect([(f * w - 1.0).clamp(0.0, w - 2.0), -6.0, 2.0, h + 12.0], 1.0, pc);
            }
            shape
        })
    }
}

#[cfg(test)]
mod tests {
    use super::pool;

    #[test]
    fn pooling_keeps_peaks_and_stretches() {
        assert_eq!(pool(&[0.1, 0.9, 0.2, 0.4], 2), vec![0.9, 0.4]);
        assert_eq!(pool(&[0.5], 3), vec![0.5, 0.5, 0.5]);
        assert_eq!(pool(&[], 2), vec![0.0, 0.0]);
    }
}
