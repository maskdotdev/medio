//! A take's trim as its page makes it: where it starts and ends, the parts cut out between, the
//! parts that play faster or slower, and how much smaller its picture is made. Nothing here
//! touches a file. Save hands what's kept to the engine, which copies those parts into a new
//! file without encoding them again, or encodes the take again where a part plays at another
//! speed or it's made smaller (`medio_screen::cut`).

pub use medio_screen::{Part, Shrink};

/// No part shorter than this is cut, and nothing shorter is kept: a slip of the pointer isn't an
/// edit, and a take always has something in it.
pub const LEAST: f64 = 0.1;

/// The speeds a part can be given, slowest first.
pub const SPEEDS: [f64; 6] = [0.5, 1.0, 1.5, 2.0, 4.0, 8.0];

/// The trim: the take's `length`, where it starts and ends now, the parts cut out between, in
/// order and apart, the parts that play at another speed, in order and apart, and how its
/// picture is made smaller. A cut or a speed the ends have moved past stays, so moving an end
/// back brings it back; only the part of it between the ends counts.
#[derive(Debug, Clone, PartialEq)]
pub struct Edit {
    pub length: f64,
    pub start: f64,
    pub end: f64,
    pub cuts: Vec<(f64, f64)>,
    pub speeds: Vec<Part>,
    pub shrink: Shrink,
}

impl Edit {
    pub fn new(length: f64) -> Edit {
        let length = if length.is_finite() { length.max(0.0) } else { 0.0 };
        Edit { length, start: 0.0, end: length, cuts: Vec::new(), speeds: Vec::new(), shrink: Shrink::default() }
    }

    /// The parts kept, in order: from the start to the end, less the cuts.
    pub fn keep(&self) -> Vec<(f64, f64)> {
        parts(self.start, self.end, &self.cuts)
    }

    /// The parts kept, each at its speed: those of [`Edit::keep`], split where a speed starts or
    /// ends.
    pub fn pieces(&self) -> Vec<Part> {
        let mut out = Vec::new();
        for (a, b) in self.keep() {
            let mut at = a;
            for s in self.speeds.iter().filter(|s| s.end > a && s.start < b) {
                let (from, to) = (s.start.max(a), s.end.min(b));
                if from > at {
                    out.push(Part::new(at, from));
                }
                out.push(Part { start: from, end: to, rate: s.rate });
                at = to;
            }
            if b > at {
                out.push(Part::new(at, b));
            }
        }
        out
    }

    /// How long the take plays once trimmed, each part at its speed.
    pub fn kept(&self) -> f64 {
        self.pieces().iter().map(Part::length).sum()
    }

    /// Whether it's any different from the take as it is.
    pub fn changed(&self) -> bool {
        self.start > 0.0 || self.end < self.length || self.cuts_shown().next().is_some() || self.retimed() || !self.shrink.is_none()
    }

    /// Whether saving encodes the take again: a part kept plays at another speed, or it's made
    /// smaller.
    pub fn encodes(&self) -> bool {
        self.retimed() || !self.shrink.is_none()
    }

    /// Whether a part kept plays at another speed, so saving encodes the take again.
    pub fn retimed(&self) -> bool {
        self.pieces().iter().any(Part::retimed)
    }

    /// The speeds between the ends, cut to them: what the bar shows.
    pub fn speeds_shown(&self) -> impl Iterator<Item = Part> + '_ {
        self.speeds.iter().map(|s| Part { start: s.start.max(self.start), end: s.end.min(self.end), rate: s.rate }).filter(|s| s.end > s.start)
    }

    /// How fast the take plays at `t`.
    pub fn rate_at(&self, t: f64) -> f64 {
        self.speeds.iter().find(|s| t >= s.start && t < s.end).map_or(1.0, |s| s.rate)
    }

    /// The speed all of `a`..`b` plays at, or None where it plays at more than one.
    pub fn rate_of(&self, a: f64, b: f64) -> Option<f64> {
        let (a, b) = (a.min(b), a.max(b));
        // The speed changes only where one starts or ends.
        let split = self.speeds.iter().flat_map(|s| [s.start, s.end]).any(|x| x > a + 1e-9 && x < b - 1e-9);
        (!split).then(|| self.rate_at(a))
    }

    /// Plays `a`..`b` at `rate`, and whether it changed anything: 1 plays it as recorded. Only
    /// the part between the ends is given it, and none too short to be meant.
    pub fn set_speed(&mut self, a: f64, b: f64, rate: f64) -> bool {
        let (a, b) = (a.min(b).max(self.start), a.max(b).min(self.end));
        if (b - a).partial_cmp(&LEAST).is_none_or(std::cmp::Ordering::is_lt) || !rate.is_finite() {
            return false;
        }
        let rate = rate.clamp(Part::SLOWEST, Part::FASTEST);
        let mut next = Vec::with_capacity(self.speeds.len() + 2);
        for &s in &self.speeds {
            if s.end <= a || s.start >= b {
                next.push(s);
                continue;
            }
            // What's left of a speed the part lands in, either side of it, unless only a sliver.
            if a - s.start >= LEAST / 2.0 {
                next.push(Part { end: a, ..s });
            }
            if s.end - b >= LEAST / 2.0 {
                next.push(Part { start: b, ..s });
            }
        }
        if (rate - 1.0).abs() > 1e-6 {
            next.push(Part { start: a, end: b, rate });
        }
        next.sort_by(|x, y| x.start.total_cmp(&y.start));
        // Speeds that meet at the same rate are one.
        let mut joined: Vec<Part> = Vec::with_capacity(next.len());
        for s in next {
            match joined.last_mut() {
                Some(last) if last.rate == s.rate && s.start <= last.end + 1e-9 => last.end = last.end.max(s.end),
                _ => joined.push(s),
            }
        }
        let changed = joined != self.speeds;
        self.speeds = joined;
        changed
    }

    /// The next place after `t` where the speed changes, if one comes before the end.
    pub fn next_speed(&self, t: f64) -> Option<f64> {
        self.speeds.iter().flat_map(|s| [s.start, s.end]).filter(|&x| x > t + 1e-6 && x < self.end).fold(None, |m, x| Some(m.map_or(x, |m: f64| m.min(x))))
    }

    /// The cuts between the ends, cut to them: what the bar shows, and what's left out.
    pub fn cuts_shown(&self) -> impl Iterator<Item = (f64, f64)> + '_ {
        self.cuts.iter().map(|&(a, b)| (a.max(self.start), b.min(self.end))).filter(|(a, b)| b > a)
    }

    /// The start at `t`, or as near as it can be while something stays kept.
    pub fn set_start(&mut self, t: f64) {
        let latest = latest_start(self.end, &self.cuts);
        self.start = t.clamp(0.0, latest.max(0.0));
    }

    /// The end at `t`, or as near as it can be while something stays kept.
    pub fn set_end(&mut self, t: f64) {
        let earliest = earliest_end(self.start, self.length, &self.cuts);
        self.end = t.clamp(earliest.min(self.length), self.length);
    }

    /// Cuts `a`..`b` out, and whether it did. A part that runs to an end moves that end instead,
    /// and one that would leave nothing, or is too short to be meant, isn't cut.
    pub fn cut(&mut self, a: f64, b: f64) -> bool {
        let (a, b) = (a.min(b).max(self.start), a.max(b).min(self.end));
        // NaN, too, is too short.
        if (b - a).partial_cmp(&LEAST).is_none_or(std::cmp::Ordering::is_lt) {
            return false;
        }
        let mut next = self.clone();
        match (a - self.start < LEAST / 2.0, self.end - b < LEAST / 2.0) {
            (true, true) => return false,
            (true, false) => next.start = b,
            (false, true) => next.end = a,
            (false, false) => {
                next.cuts.push((a, b));
                next.cuts = merged(next.cuts);
            }
        }
        if next.kept() < LEAST {
            return false;
        }
        *self = next;
        true
    }

    /// Where playback at `t` goes on from, where that isn't `t`: the start, from before it, or a
    /// cut's end, from inside it. None from the end on, where it stops ([`Edit::ended`]).
    pub fn skip(&self, t: f64) -> Option<f64> {
        if t >= self.end {
            return None;
        }
        if t < self.start {
            return Some(self.start);
        }
        self.cuts_shown().find(|&(a, b)| t >= a && t < b).map(|(_, b)| b).filter(|&b| b < self.end)
    }

    /// Whether playback at `t` is past what's kept: from the end, or in a cut that runs to it.
    pub fn ended(&self, t: f64) -> bool {
        t >= self.end - 0.02 || self.cuts_shown().any(|(a, b)| t >= a && b >= self.end)
    }

    /// `wave`, drawn over the whole take, cut to the parts kept, each as long as it plays: a part
    /// twice as fast has half its bars, each the louder of two.
    pub fn wave(&self, wave: &[u8]) -> Vec<u8> {
        if self.length <= 0.0 || wave.is_empty() {
            return Vec::new();
        }
        let n = wave.len() as f64;
        let at = |t: f64| ((t / self.length * n).round() as usize).min(wave.len());
        self.pieces().into_iter().flat_map(|p| {
            let (i, j) = (at(p.start), at(p.end));
            // A part too short for a bar of its own still has one.
            let j = j.max((i + 1).min(wave.len()));
            let bars = &wave[i.min(j)..j];
            if !p.retimed() || bars.is_empty() {
                return bars.to_vec();
            }
            let count = (bars.len() as f64 / p.rate).round().max(1.0) as usize;
            (0..count).map(|k| {
                let from = (k * bars.len() / count).min(bars.len() - 1);
                let to = ((k + 1) * bars.len() / count).clamp(from + 1, bars.len());
                bars[from..to].iter().copied().max().unwrap_or(0)
            }).collect()
        }).collect()
    }
}

/// `start`..`end` less `cuts`, in order.
fn parts(start: f64, end: f64, cuts: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut kept = Vec::new();
    let mut at = start;
    for &(a, b) in cuts {
        let (a, b) = (a.max(start), b.min(end));
        if b <= a {
            continue;
        }
        if a > at {
            kept.push((at, a));
        }
        at = at.max(b);
    }
    if end > at {
        kept.push((at, end));
    }
    kept
}

/// The latest start that still keeps [`LEAST`] before `end`.
fn latest_start(end: f64, cuts: &[(f64, f64)]) -> f64 {
    let mut need = LEAST;
    for (a, b) in parts(0.0, end, cuts).into_iter().rev() {
        if b - a >= need {
            return b - need;
        }
        need -= b - a;
    }
    0.0
}

/// The earliest end that still keeps [`LEAST`] after `start`.
fn earliest_end(start: f64, length: f64, cuts: &[(f64, f64)]) -> f64 {
    let mut need = LEAST;
    for (a, b) in parts(start, length, cuts) {
        if b - a >= need {
            return a + need;
        }
        need -= b - a;
    }
    length
}

/// Cuts in order, those that overlap or touch made one.
fn merged(mut cuts: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    cuts.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut out: Vec<(f64, f64)> = Vec::with_capacity(cuts.len());
    for (a, b) in cuts {
        match out.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

/// A take's trim on its page: the edit, the steps Undo goes back through, and the part chosen to
/// cut, with what a drag on the bar has hold of.
#[derive(Debug, Clone, PartialEq)]
pub struct Trim {
    pub id: String,
    pub edit: Edit,
    pub past: Vec<Edit>,
    /// A part dragged across, or marked, for ⌫ to cut.
    pub chosen: Option<(f64, f64)>,
    /// Marking a part to cut, a click at each end of it (X): `Some(None)` until the first click,
    /// then where the part starts.
    pub marking: Option<Option<f64>>,
    /// While marking, where on the take the pointer is over the bar: where a click would mark.
    pub over: Option<f64>,
    pub grab: Option<Grab>,
    /// The edit as the drag found it: a step for Undo once it lets go, if it changed anything.
    pub before: Option<Edit>,
    /// Saving, and how far the copy is: 0 to 1. With whether it replaces the take.
    pub saving: Option<(f32, bool)>,
    /// Where playback last jumped over a cut to, and when, so a seek still on its way isn't
    /// asked again.
    pub jumped: Option<(f64, f64)>,
}

/// What a drag on the trim bar has hold of.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Grab {
    Start,
    End,
    /// The playhead, and from where, should the drag go on to choose a part.
    Choose(f64),
}

impl Trim {
    pub fn new(id: &str, length: f64) -> Trim {
        Trim { id: id.to_owned(), edit: Edit::new(length), past: Vec::new(), chosen: None, marking: None, over: None, grab: None, before: None, saving: None, jumped: None }
    }

    /// Makes a change Undo can go back on: kept as a step where it changed anything.
    pub fn step(&mut self, change: impl FnOnce(&mut Edit) -> bool) -> bool {
        let was = self.edit.clone();
        let done = change(&mut self.edit) && self.edit != was;
        if done {
            self.past.push(was);
        }
        done
    }

    /// X: marking a part to cut starts, or stops if it had.
    pub fn toggle_marking(&mut self) {
        self.marking = if self.marking.is_some() { None } else { Some(None) };
        self.over = None;
        if self.marking.is_some() {
            self.chosen = None;
        }
    }

    /// A mark at `t`, while marking: where the part starts, then where it ends, which chooses
    /// the part between for ⌫ and stops marking. An end too near the start to cut isn't one,
    /// and marking waits for another. Whether it was marking.
    pub fn mark(&mut self, t: f64) -> bool {
        match self.marking {
            None => false,
            Some(None) => {
                self.marking = Some(Some(t));
                self.chosen = None;
                true
            }
            Some(Some(from)) => {
                let (a, b) = (from.min(t).max(self.edit.start), from.max(t).min(self.edit.end));
                if b - a >= LEAST {
                    self.chosen = Some((a, b));
                    self.marking = None;
                    self.over = None;
                }
                true
            }
        }
    }

    /// Back a step, and whether there was one.
    pub fn undo(&mut self) -> bool {
        match self.past.pop() {
            Some(edit) => {
                self.edit = edit;
                self.chosen = None;
                true
            }
            None => false,
        }
    }
}

/// A trimmed take's title: the take's, said to be trimmed, once.
pub fn title(of: &str) -> String {
    if of.ends_with(" Trimmed") { of.to_owned() } else { format!("{of} Trimmed") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_marks_choose_the_part_between_in_either_order() {
        let mut t = Trim::new("a", 10.0);
        assert!(!t.mark(2.0), "not marking, a click marks nothing");
        t.toggle_marking();
        assert!(t.mark(6.0));
        assert_eq!(t.marking, Some(Some(6.0)));
        assert!(t.mark(2.5));
        assert_eq!((t.chosen, t.marking), (Some((2.5, 6.0)), None));
    }

    #[test]
    fn a_mark_past_an_end_chooses_up_to_it_and_one_too_near_waits() {
        let mut t = Trim::new("a", 10.0);
        t.edit.set_end(8.0);
        t.toggle_marking();
        t.mark(5.0);
        t.mark(5.0 + LEAST / 2.0);
        assert_eq!((t.chosen, t.marking), (None, Some(Some(5.0))), "too near the first: still marking");
        t.mark(9.5);
        assert_eq!(t.chosen, Some((5.0, 8.0)));
    }

    #[test]
    fn marking_again_stops_it_and_starting_lets_go_of_the_part_chosen() {
        let mut t = Trim::new("a", 10.0);
        t.chosen = Some((1.0, 2.0));
        t.toggle_marking();
        assert_eq!((t.chosen, t.marking), (None, Some(None)));
        t.mark(3.0);
        t.toggle_marking();
        assert_eq!(t.marking, None);
    }

    #[test]
    fn an_untouched_take_keeps_everything() {
        let e = Edit::new(10.0);
        assert_eq!(e.keep(), vec![(0.0, 10.0)]);
        assert!(!e.changed());
        assert_eq!(e.kept(), 10.0);
    }

    #[test]
    fn ends_and_cuts_keep_what_is_between() {
        let mut e = Edit::new(10.0);
        e.set_start(1.0);
        e.set_end(9.0);
        assert!(e.cut(3.0, 4.0));
        assert!(e.cut(6.0, 5.0), "a part dragged leftward is cut the same");
        assert_eq!(e.keep(), vec![(1.0, 3.0), (4.0, 5.0), (6.0, 9.0)]);
        assert!((e.kept() - 6.0).abs() < 1e-9);
        assert!(e.changed());
    }

    #[test]
    fn cuts_that_meet_become_one() {
        let mut e = Edit::new(10.0);
        assert!(e.cut(2.0, 4.0));
        assert!(e.cut(3.0, 6.0));
        assert!(e.cut(6.0, 7.0));
        assert_eq!(e.cuts, vec![(2.0, 7.0)]);
    }

    #[test]
    fn a_cut_to_an_end_moves_that_end() {
        let mut e = Edit::new(10.0);
        assert!(e.cut(0.0, 2.0));
        assert_eq!((e.start, e.cuts.len()), (2.0, 0));
        assert!(e.cut(8.0, 10.0));
        assert_eq!(e.end, 8.0);
    }

    #[test]
    fn nothing_is_cut_that_would_leave_nothing() {
        let mut e = Edit::new(10.0);
        assert!(!e.cut(0.0, 10.0));
        assert!(!e.cut(4.0, 4.05), "too short to be meant");
        assert!(e.cut(1.0, 9.0));
        assert!(!e.cut(0.0, 1.0) || e.kept() >= LEAST);
        assert!(e.kept() >= LEAST);
    }

    #[test]
    fn the_ends_stop_short_of_leaving_nothing() {
        let mut e = Edit::new(10.0);
        e.cut(5.0, 9.0);
        e.set_start(20.0);
        assert!((e.start - 9.9).abs() < 1e-9, "the start stops LEAST before the end: {}", e.start);
        let mut e = Edit::new(10.0);
        e.cut(2.0, 9.0);
        e.set_end(9.5);
        e.set_start(9.45);
        assert!(e.kept() >= LEAST - 1e-9);
        e.set_end(-1.0);
        assert!(e.end > e.start && e.kept() >= LEAST - 1e-9);
    }

    #[test]
    fn a_cut_past_an_end_comes_back_with_it() {
        let mut e = Edit::new(10.0);
        e.cut(2.0, 3.0);
        e.set_start(4.0);
        assert!(e.cuts_shown().next().is_none());
        assert_eq!(e.keep(), vec![(4.0, 10.0)]);
        e.set_start(0.0);
        assert_eq!(e.keep(), vec![(0.0, 2.0), (3.0, 10.0)]);
    }

    #[test]
    fn playback_skips_what_is_cut_and_stops_at_the_end() {
        let mut e = Edit::new(10.0);
        e.set_start(1.0);
        e.set_end(8.0);
        e.cut(3.0, 4.0);
        assert_eq!(e.skip(0.5), Some(1.0));
        assert_eq!(e.skip(2.0), None);
        assert_eq!(e.skip(3.5), Some(4.0));
        assert_eq!(e.skip(8.0), None);
        assert!(e.ended(8.0) && !e.ended(7.0));
    }

    #[test]
    fn the_wave_keeps_the_kept_parts_bars() {
        let mut e = Edit::new(10.0);
        let wave: Vec<u8> = (0..100).collect();
        e.set_start(1.0);
        e.set_end(9.0);
        e.cut(3.0, 5.0);
        let w = e.wave(&wave);
        assert_eq!(w.len(), 60);
        assert_eq!((w[0], w[19], w[20], w[59]), (10, 29, 50, 89));
    }

    #[test]
    fn undo_goes_back_a_step_at_a_time() {
        let mut t = Trim::new("a", 10.0);
        assert!(t.step(|e| e.cut(2.0, 3.0)));
        assert!(t.step(|e| {
            e.set_start(1.0);
            true
        }));
        assert!(!t.step(|e| e.cut(2.0, 2.01)), "nothing changed, so no step");
        assert_eq!(t.past.len(), 2);
        assert!(t.undo());
        assert_eq!(t.edit.start, 0.0);
        assert!(t.undo());
        assert!(!t.edit.changed());
        assert!(!t.undo());
    }

    #[test]
    fn a_part_at_another_speed_plays_for_as_long_as_its_speed_says() {
        let mut e = Edit::new(10.0);
        assert!(e.set_speed(2.0, 6.0, 2.0));
        assert_eq!(e.pieces(), vec![Part::new(0.0, 2.0), Part { start: 2.0, end: 6.0, rate: 2.0 }, Part::new(6.0, 10.0)]);
        assert!((e.kept() - 8.0).abs() < 1e-9);
        assert!(e.changed() && e.retimed());
        assert_eq!((e.rate_at(1.0), e.rate_at(2.0), e.rate_at(5.9), e.rate_at(6.0)), (1.0, 2.0, 2.0, 1.0));
        assert_eq!(e.next_speed(0.0), Some(2.0));
        assert_eq!(e.next_speed(2.0), Some(6.0));
        assert_eq!(e.next_speed(6.0), None);
    }

    #[test]
    fn a_speed_set_over_another_takes_its_place_there() {
        let mut e = Edit::new(10.0);
        e.set_speed(2.0, 8.0, 2.0);
        assert!(e.set_speed(4.0, 5.0, 4.0));
        assert_eq!(e.speeds.iter().map(|s| (s.start, s.end, s.rate)).collect::<Vec<_>>(), vec![(2.0, 4.0, 2.0), (4.0, 5.0, 4.0), (5.0, 8.0, 2.0)]);
        assert_eq!(e.rate_of(4.0, 5.0), Some(4.0));
        assert_eq!(e.rate_of(3.0, 5.0), None, "two speeds");
        assert!(e.set_speed(4.0, 5.0, 2.0), "the same speed as either side joins them");
        assert_eq!(e.speeds, vec![Part { start: 2.0, end: 8.0, rate: 2.0 }]);
        assert!(!e.set_speed(3.0, 4.0, 2.0), "already at that speed");
        assert!(e.set_speed(0.0, 10.0, 1.0), "as recorded");
        assert!(e.speeds.is_empty() && !e.changed());
        assert_eq!(e.rate_of(0.0, 10.0), Some(1.0));
    }

    #[test]
    fn a_speed_is_given_only_between_the_ends_and_not_too_short_a_part() {
        let mut e = Edit::new(10.0);
        e.set_start(1.0);
        e.set_end(9.0);
        assert!(!e.set_speed(4.0, 4.05, 2.0));
        assert!(!e.set_speed(4.0, 4.0, f64::NAN));
        assert!(e.set_speed(0.0, 3.0, 100.0));
        assert_eq!(e.speeds, vec![Part { start: 1.0, end: 3.0, rate: Part::FASTEST }]);
    }

    #[test]
    fn a_cut_in_a_part_at_another_speed_is_left_out_of_it() {
        let mut e = Edit::new(10.0);
        e.set_speed(2.0, 8.0, 4.0);
        e.cut(4.0, 6.0);
        assert_eq!(e.pieces(), vec![Part::new(0.0, 2.0), Part { start: 2.0, end: 4.0, rate: 4.0 }, Part { start: 6.0, end: 8.0, rate: 4.0 }, Part::new(8.0, 10.0)]);
        assert!((e.kept() - 5.0).abs() < 1e-9);
        e.set_start(3.0);
        e.set_end(7.0);
        assert_eq!(e.speeds_shown().collect::<Vec<_>>(), vec![Part { start: 3.0, end: 7.0, rate: 4.0 }]);
    }

    #[test]
    fn the_wave_of_a_faster_part_has_fewer_bars_and_a_slower_one_more() {
        let mut e = Edit::new(10.0);
        let wave: Vec<u8> = (0..100).collect();
        e.set_speed(0.0, 4.0, 2.0);
        e.set_speed(8.0, 10.0, 0.5);
        let w = e.wave(&wave);
        assert_eq!(w.len(), 20 + 40 + 40);
        assert_eq!((w[0], w[19], w[20]), (1, 39, 40), "each bar the louder of two");
        assert_eq!((w[60], w[61], w[99]), (80, 80, 99), "each bar twice");
    }

    #[test]
    fn a_speed_is_a_step_undo_goes_back_on() {
        let mut t = Trim::new("a", 10.0);
        assert!(t.step(|e| e.set_speed(1.0, 3.0, 2.0)));
        assert!(!t.step(|e| e.set_speed(1.0, 3.0, 2.0)));
        assert!(t.undo());
        assert!(t.edit.speeds.is_empty());
    }

    #[test]
    fn a_trimmed_title_says_so_once() {
        assert_eq!(title("Safari, Nov 29 at 11:47"), "Safari, Nov 29 at 11:47 Trimmed");
        assert_eq!(title("Talk Trimmed"), "Talk Trimmed");
    }
}
