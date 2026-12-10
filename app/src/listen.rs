//! Microphone's waveform at rest: what the microphone hears before a take, scrolling as the live
//! scope does while one runs. Its device is open only while the waveform shows
//! (`State::listen_to`), so macOS's microphone indicator is on only then.

use medio_tap::{Monitor, PEAKS_PER_SECOND};
use rune::Live;
use std::cell::{Cell, RefCell};

/// Bars in the waveform, newest on the right: 3 pt apart they span the large form's text column.
pub const LISTEN_BARS: usize = 174;
pub const LISTEN_PITCH: f32 = 3.0;
pub const LISTEN_BAR_W: f32 = 2.0;
/// The waveform's height in the large form, and in the row a short window shows instead.
pub const LISTEN_H: f32 = 56.0;
pub const LISTEN_SMALL_H: f32 = 40.0;

/// The microphone heard at rest, and the bars it draws, set every frame without rebuilding the view.
pub struct Listen {
    /// The microphone heard, by uid, and its monitor once it's open: None while it opens.
    pub on: Option<(String, Option<Box<Monitor>>)>,
    /// A microphone that couldn't be heard: not tried again until the inputs or the permission change.
    pub failed: Option<String>,
    /// Poll clock as the first sound came.
    started_t: Option<f64>,
    /// Seconds of sound heard.
    seconds: f64,
    /// Smoothed wall-clock lead over the sound heard, so the bars scroll on the display clock
    /// without running ahead of it (`Session::lag`).
    lag: f64,
    /// The newest peaks, and how many came before the first of them.
    peaks: Vec<f32>,
    base: usize,
    pub bars: Vec<Live<[f32; 4]>>,
    pub strip: Live<[f32; 2]>,
    height: Cell<f32>,
    /// Each bar's level on the display scale, so a new height redraws them without new sound.
    shown: RefCell<Vec<f32>>,
}

fn idle_bar(i: usize, height: f32) -> [f32; 4] {
    [i as f32 * LISTEN_PITCH, (height - 2.0) / 2.0, LISTEN_BAR_W, 2.0]
}

impl Listen {
    pub fn new() -> Self {
        Listen {
            on: None,
            failed: None,
            started_t: None,
            seconds: 0.0,
            lag: 0.0,
            peaks: Vec::new(),
            base: 0,
            bars: (0..LISTEN_BARS).map(|i| Live::new(idle_bar(i, LISTEN_H))).collect(),
            strip: Live::new([0.0, 0.0]),
            height: Cell::new(LISTEN_H),
            shown: RefCell::new(vec![0.0; LISTEN_BARS]),
        }
    }

    pub fn height(&self) -> f32 {
        self.height.get()
    }

    /// Sets the field's height as the view lays it out, redrawing the bars at it.
    pub fn set_height(&self, height: f32) {
        if self.height.replace(height) != height {
            self.relayout();
        }
    }

    fn relayout(&self) {
        let field = self.height.get();
        let reach = field - 4.0;
        for (i, (bar, level)) in self.bars.iter().zip(self.shown.borrow().iter()).enumerate() {
            let h = (level * reach).max(2.0);
            bar.set([i as f32 * LISTEN_PITCH, (field - h) / 2.0, LISTEN_BAR_W, h]);
        }
    }

    /// Lets go of what was heard, handing back the monitor to be closed off the UI thread.
    pub fn stop(&mut self) -> Option<Box<Monitor>> {
        let monitor = self.on.take().and_then(|(_, m)| m);
        self.started_t = None;
        (self.seconds, self.lag, self.base) = (0.0, 0.0, 0);
        self.peaks.clear();
        self.shown.borrow_mut().fill(0.0);
        for (i, bar) in self.bars.iter().enumerate() {
            bar.set(idle_bar(i, self.height.get()));
        }
        self.strip.set([0.0, 0.0]);
        monitor
    }

    /// Takes what the monitor heard since the last frame.
    pub fn hear(&mut self) {
        if let Some((_, Some(monitor))) = &self.on {
            monitor.take_peaks(&mut self.peaks);
            self.seconds = monitor.levels().seconds;
        }
    }

    /// The scripted microphone of scenes and `--demo`: someone talking, `history` seconds in by
    /// the first frame, so a snapshot shows it.
    pub fn hear_demo(&mut self, t: f64, history: f64) {
        let started = *self.started_t.get_or_insert(t - history);
        self.seconds = (t - started).max(0.0);
        let total = (self.seconds * PEAKS_PER_SECOND) as usize;
        while self.base + self.peaks.len() < total {
            self.peaks.push(crate::demo::voice(self.base + self.peaks.len()));
        }
    }

    /// Draws the newest peaks, scrolled smoothly on the poll clock `t`.
    pub fn draw(&mut self, t: f64) {
        if self.seconds <= 0.0 {
            return;
        }
        let started = *self.started_t.get_or_insert(t - self.seconds);
        let wall = t - started;
        let lead = (wall - self.seconds).max(0.0);
        self.lag += (lead - self.lag) * 0.02;
        if lead < self.lag {
            self.lag = lead;
        }
        let shown = (wall - self.lag - 0.012).clamp(0.0, self.seconds);
        let total = self.base + self.peaks.len();
        let position = (shown * PEAKS_PER_SECOND).min(total as f64);
        let frac = position.fract();
        // Never before what's kept: the clock trails the newest sound by a frame or two at most.
        let whole = (position.floor() as usize).max(self.base);
        let start = whole.saturating_sub(LISTEN_BARS).max(self.base);
        let visible = &self.peaks[start - self.base..whole - self.base];
        let pad = LISTEN_BARS - visible.len();
        {
            let mut shown = self.shown.borrow_mut();
            for (i, level) in shown.iter_mut().enumerate() {
                *level = if i < pad { 0.0 } else { medio_tap::display_level(visible[i - pad]) };
            }
        }
        self.relayout();
        self.strip.set([-(frac as f32) * LISTEN_PITCH, 0.0]);
        // Only what the bars can still show is kept, however long it listens.
        let keep = LISTEN_BARS * 2;
        if self.peaks.len() > keep * 2 {
            let drop = self.peaks.len() - keep;
            self.peaks.drain(..drop);
            self.base += drop;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_what_the_bars_can_show() {
        let mut listen = Listen::new();
        for frame in 0..3000 {
            listen.hear_demo(frame as f64 / 60.0, 0.0);
            listen.draw(frame as f64 / 60.0);
        }
        assert!(listen.peaks.len() <= LISTEN_BARS * 4);
        assert_eq!(listen.base + listen.peaks.len(), (listen.seconds * PEAKS_PER_SECOND) as usize);
        // The newest bar is the newest peak drawn, not one dropped.
        assert!(listen.shown.borrow().iter().any(|&l| l > 0.0));
    }

    #[test]
    fn stopping_flattens_the_bars() {
        let mut listen = Listen::new();
        listen.hear_demo(5.0, 5.0);
        listen.draw(5.0);
        assert!(listen.shown.borrow().iter().any(|&l| l > 0.0));
        assert!(listen.stop().is_none());
        assert!(listen.shown.borrow().iter().all(|&l| l == 0.0));
        assert_eq!(listen.bars[3].get(), idle_bar(3, LISTEN_H));
    }
}
