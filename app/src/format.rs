//! Text for durations, sizes and dates, in the Mac's local time.

use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_unix() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// `0:07`, `2:14`, `1:02:03`.
pub fn clock(seconds: f64) -> String {
    let total = seconds.max(0.0).floor() as u64;
    let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// A length as VoiceOver says it: "1 hour, 2 minutes, 3 seconds".
pub fn spoken(seconds: f64) -> String {
    let total = seconds.max(0.0).floor() as u64;
    let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
    let unit = |n: u64, one: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") };
    let mut parts = Vec::new();
    if h > 0 {
        parts.push(unit(h, "hour"));
    }
    if m > 0 {
        parts.push(unit(m, "minute"));
    }
    if s > 0 || parts.is_empty() {
        parts.push(unit(s, "second"));
    }
    parts.join(", ")
}

/// The recording timer: `00:07.4`, `1:02:03.0`.
pub fn timer(seconds: f64) -> String {
    let tenths = (seconds.max(0.0) * 10.0).floor() as u64;
    let total = tenths / 10;
    let (h, m, s, t) = (total / 3600, total / 60 % 60, total % 60, tenths % 10);
    if h > 0 { format!("{h}:{m:02}:{s:02}.{t}") } else { format!("{m:02}:{s:02}.{t}") }
}

/// `840 KB`, `4.1 MB`, `1.2 GB`.
pub fn bytes(n: u64) -> String {
    let n = n as f64;
    if n < 1_000_000.0 {
        format!("{:.0} KB", (n / 1000.0).max(1.0))
    } else if n < 1_000_000_000.0 {
        format!("{:.1} MB", n / 1_000_000.0)
    } else {
        format!("{:.2} GB", n / 1_000_000_000.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Local {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    /// Days since the epoch in local time, for "today" and "yesterday".
    pub day_number: i64,
}

pub fn local(unix: i64) -> Local {
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let t: libc::time_t = unix as libc::time_t;
    unsafe { libc::localtime_r(&t, &mut tm) };
    let offset = tm.tm_gmtoff;
    Local {
        year: tm.tm_year + 1900,
        month: tm.tm_mon as u32 + 1,
        day: tm.tm_mday as u32,
        hour: tm.tm_hour as u32,
        minute: tm.tm_min as u32,
        second: tm.tm_sec as u32,
        day_number: (unix + offset).div_euclid(86_400),
    }
}

/// Whether this Mac shows times on a 24-hour clock. Headless runs use one, so snapshots match.
fn clock_24h() -> bool {
    static H24: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *H24.get_or_init(|| {
        if rune::is_headless() {
            return true;
        }
        #[cfg(target_os = "macos")]
        {
            use objc2_foundation::{NSDateFormatter, NSLocale, NSString};
            let template = NSString::from_str("j");
            let pattern = NSDateFormatter::dateFormatFromTemplate_options_locale(&template, 0, Some(&NSLocale::currentLocale()));
            pattern.is_none_or(|p| !p.to_string().contains('a'))
        }
        #[cfg(not(target_os = "macos"))]
        true
    })
}

/// `19:26`, or `7:26 PM` where the Mac uses a 12-hour clock.
pub fn time_of_day(unix: i64) -> String {
    let at = local(unix);
    if clock_24h() {
        format!("{:02}:{:02}", at.hour, at.minute)
    } else {
        let h = match at.hour % 12 {
            0 => 12,
            h => h,
        };
        format!("{h}:{:02} {}", at.minute, if at.hour < 12 { "AM" } else { "PM" })
    }
}

/// A length in words for lists that also show times of day: `48 s`, `42 min`, `1 h 13 min`.
pub fn length(seconds: f64) -> String {
    let s = seconds.max(0.0).round() as u64;
    if s < 60 {
        return format!("{} s", s.max(1));
    }
    let minutes = (s + 30) / 60;
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// A default title's date: `Nov 27 at 19:26`, with the year when it isn't this one.
pub fn title_stamp(unix: i64, now: i64) -> String {
    let (at, today) = (local(unix), local(now));
    let month = MONTHS[(at.month as usize - 1).min(11)];
    if at.year == today.year {
        format!("{month} {} at {}", at.day, time_of_day(unix))
    } else {
        format!("{month} {}, {} at {}", at.day, at.year, time_of_day(unix))
    }
}

/// The whole date, for a file's facts: `Nov 18, 2026 at 22:17`.
pub fn full_date(unix: i64) -> String {
    let at = local(unix);
    format!("{} {}, {} at {}", MONTHS[(at.month as usize - 1).min(11)], at.day, at.year, time_of_day(unix))
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// `Today at 14:32`, `Yesterday at 09:10`, `Nov 25 at 18:04`, `Nov 25, 2025`.
pub fn when(unix: i64, now: i64) -> String {
    let (at, today) = (local(unix), local(now));
    let time = time_of_day(unix);
    let month = MONTHS[(at.month as usize - 1).min(11)];
    match today.day_number - at.day_number {
        0 => format!("Today at {time}"),
        1 => format!("Yesterday at {time}"),
        _ if at.year == today.year => format!("{month} {} at {time}", at.day),
        _ => format!("{month} {}, {}", at.day, at.year),
    }
}

/// Short form for list rows: `14:32`, `Yesterday`, `Nov 25`, `Nov 25, 2025`.
pub fn short_when(unix: i64, now: i64) -> String {
    let (at, today) = (local(unix), local(now));
    let month = MONTHS[(at.month as usize - 1).min(11)];
    match today.day_number - at.day_number {
        0 => time_of_day(unix),
        1 => "Yesterday".into(),
        _ if at.year == today.year => format!("{month} {}", at.day),
        _ => format!("{month} {}, {}", at.day, at.year),
    }
}

/// File-name stamp: `2026-11-27 14.32.05`.
pub fn stamp(unix: i64) -> String {
    let at = local(unix);
    format!("{}-{:02}-{:02} {:02}.{:02}.{:02}", at.year, at.month, at.day, at.hour, at.minute, at.second)
}

/// A path with the home folder written as `~`.
pub fn tilde(path: &std::path::Path) -> String {
    match std::env::var_os("HOME").map(std::path::PathBuf::from) {
        Some(home) if path.starts_with(&home) => {
            let rest = path.strip_prefix(&home).unwrap_or(path);
            if rest.as_os_str().is_empty() { "~".into() } else { format!("~/{}", rest.display()) }
        }
        _ => path.display().to_string(),
    }
}

/// A name cut to `most` columns by an ellipsis in its middle, as Finder cuts a long one: its
/// start and its end both still show. Cut between whole characters as they're seen (an emoji
/// with its skin tone or its family, a letter with its accents), each wide one (an emoji, a
/// Chinese, Japanese or Korean character) taking two columns. The start keeps any odd one over.
pub fn middle(name: &str, most: usize) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    let marks: Vec<(&str, usize)> = name.graphemes(true).map(|g| (g, columns(g))).collect();
    if marks.iter().map(|m| m.1).sum::<usize>() <= most || most < 3 {
        return name.to_owned();
    }
    let room = most - 1;
    // The start takes its half first, then the end what's left: a wide one that won't fit the
    // start's half leaves its column to the end.
    let (mut head, mut front) = (0, 0);
    while head < marks.len() && front + marks[head].1 <= room - room / 2 {
        front += marks[head].1;
        head += 1;
    }
    let (mut tail, mut back) = (marks.len(), 0);
    while tail > head && front + back + marks[tail - 1].1 <= room {
        back += marks[tail - 1].1;
        tail -= 1;
    }
    let take = |m: &[(&str, usize)]| m.iter().map(|m| m.0).collect::<String>();
    format!("{}…{}", take(&marks[..head]), take(&marks[tail..]))
}

/// How many columns a character as seen takes: two for an emoji or a Chinese, Japanese or Korean
/// character, which draw about twice a letter's width; one for anything else.
fn columns(g: &str) -> usize {
    let wide = |c: char| matches!(c as u32, 0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F000..=0x1FAFF | 0x20000..=0x3FFFD);
    // The symbols under the planes above that show as emoji by themselves (Unicode's
    // Emoji_Presentation): ⌚, ⏳, ☕, ⚡, ✅, ❌, ⭐ and the rest. Others do with U+FE0F after them.
    let emoji = |c: char| matches!(c as u32, 0x231A..=0x231B | 0x23E9..=0x23EC | 0x23F0 | 0x23F3 | 0x25FD..=0x25FE | 0x2614..=0x2615 | 0x2648..=0x2653 | 0x267F | 0x2693 | 0x26A1 | 0x26AA..=0x26AB | 0x26BD..=0x26BE | 0x26C4..=0x26C5 | 0x26CE | 0x26D4 | 0x26EA | 0x26F2..=0x26F3 | 0x26F5 | 0x26FA | 0x26FD | 0x2705 | 0x270A..=0x270B | 0x2728 | 0x274C | 0x274E | 0x2753..=0x2755 | 0x2757 | 0x2795..=0x2797 | 0x27B0 | 0x27BF | 0x2B1B..=0x2B1C | 0x2B50 | 0x2B55);
    if g.chars().any(|c| wide(c) || emoji(c) || c == '\u{FE0F}') { 2 } else { 1 }
}

/// A path as one line for the eye, cut to `most` columns in its middle: each control character
/// in it as its picture (a line break as ␊, a tab as ␉), so a folder's name that holds them
/// shows what it holds without breaking the line it's on.
pub fn shown(path: &str, most: usize) -> String {
    let pictured: String = path.chars().map(|c| match c as u32 {
        n @ 0..=0x1F => char::from_u32(0x2400 + n).unwrap_or(c),
        0x7F => '\u{2421}',
        0x85 | 0x2028 | 0x2029 => '\u{2424}',
        _ if c.is_control() => '\u{FFFD}',
        _ => c,
    }).collect();
    middle(&pictured, most)
}

/// A name that holds together on one line in a sentence: its spaces don't break, and nor does
/// anything between its characters, which a line may break between where they're emoji, Chinese,
/// Japanese or Korean, or after a hyphen or an ellipsis.
pub fn unbroken(name: &str) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    name.graphemes(true).map(|g| if g == " " { "\u{a0}" } else { g }).collect::<Vec<_>>().join("\u{2060}")
}

/// A name as one line: each run of line breaks, tabs, other control characters and spaces as one
/// space, none at either end. A folder's name can hold line breaks, which a sentence mustn't.
pub fn one_line(name: &str) -> String {
    name.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_names_lose_their_middle() {
        assert_eq!(middle("Exports", 32), "Exports");
        let cut = middle("01-client-source-audio-production-interviews-and-exports", 32);
        assert_eq!(cut.chars().count(), 32);
        assert_eq!(middle("abcdefghij", 5), "ab…ij");
        assert!(cut.starts_with("01-client-source") && cut.ends_with("and-exports") && cut.contains('…'));
        // Whole emoji, each two columns wide; a family stays one.
        assert_eq!(middle(&"👨‍👩‍👧".repeat(12), 20), format!("{}…{}", "👨‍👩‍👧".repeat(5), "👨‍👩‍👧".repeat(4)));
        assert_eq!(middle("ééééééééééééééééééééééééé", 9), "éééé…éééé");
        // So are the symbols that show as emoji by themselves; the rest are one.
        assert_eq!(middle(&"⭐".repeat(20), 20), format!("{}…{}", "⭐".repeat(5), "⭐".repeat(4)));
        assert_eq!(middle(&"☆".repeat(20), 20), "☆".repeat(20));
        assert_eq!(one_line("  Client\nexports\r\n\tfinal  "), "Client exports final");
        assert_eq!(shown("~/Music/A\nB\tC", 40), "~/Music/A␊B␉C");
        assert_eq!(shown(&format!("/private/tmp/{}", "A\n".repeat(30)), 20).chars().count(), 20);
    }

    #[test]
    fn names_read_as_a_sentence() {
        assert_eq!(names(&["Safari"], 3), "Safari");
        assert_eq!(names(&["Safari", "Chrome"], 3), "Safari and Chrome");
        assert_eq!(names(&["A", "B", "C"], 3), "A, B and C");
        assert_eq!(names(&["A", "B", "C", "D"], 3), "A, B and 2 more");
        assert_eq!(names(&["A", "B", "C", "D", "E"], 3), "A, B and 3 more");
        assert_eq!(names(&["A", "B", "C"], 2), "A and 2 more");
    }

    #[test]
    fn clocks() {
        assert_eq!(clock(7.9), "0:07");
        assert_eq!(clock(134.0), "2:14");
        assert_eq!(clock(3723.0), "1:02:03");
        assert_eq!(timer(7.46), "00:07.4");
        assert_eq!(timer(3723.05), "1:02:03.0");
    }

    #[test]
    fn sizes() {
        assert_eq!(bytes(840_000), "840 KB");
        assert_eq!(bytes(12), "1 KB");
        assert_eq!(bytes(4_130_000), "4.1 MB");
        assert_eq!(bytes(1_234_000_000), "1.23 GB");
    }

    #[test]
    fn lengths_in_words() {
        assert_eq!(length(48.2), "48 s");
        assert_eq!(length(2538.0), "42 min");
        assert_eq!(length(4360.0), "1 h 13 min");
        assert_eq!(length(3600.0), "1 h");
    }

    #[test]
    fn relative_days() {
        let now = 1_795_000_000; // a fixed instant
        assert!(when(now, now).starts_with("Today at "));
        assert!(when(now - 86_400, now).starts_with("Yesterday at "));
        assert!(!short_when(now - 3 * 86_400, now).contains(':'));
    }

    #[test]
    fn dotted_lines_break_after_a_dot() {
        let line = dotted("3024 × 1964 · HEVC · 60 fps · No sound");
        assert_eq!(line, "3024\u{a0}×\u{a0}1964\u{a0}· HEVC\u{a0}· 60\u{a0}fps\u{a0}· No\u{a0}sound");
        assert_eq!(line.split(' ').count(), 4);
    }
}

/// "256 kbps · 48 kHz · Stereo" that wraps only after a "·", never inside "48 kHz", and never
/// starts a line with one.
pub fn dotted(line: &str) -> String {
    line.split(" · ").map(|fact| fact.replace(' ', "\u{a0}")).collect::<Vec<_>>().join("\u{a0}· ")
}

/// What a take cut short kept, in the one sentence every place uses: "Discord’s audio ended.
/// The 42:18 before that is saved."
pub fn kept(why: &str, seconds: f64) -> String {
    format!("{why}. The {} before that is saved.", clock(seconds))
}

/// [`kept`] as VoiceOver says it, with the length in words rather than a time of day.
pub fn kept_spoken(why: &str, seconds: f64) -> String {
    format!("{why}. The {} before that is saved.", spoken(seconds))
}

/// A line as VoiceOver should hear it: its "·" between facts a comma, its "×" between sizes
/// "by", and its line breaks commas, so nothing is read as "middle dot" or "times".
pub fn said(line: &str) -> String {
    line.replace(" · ", ", ").replace(" × ", " by ").replace('\n', ", ")
}

/// Two facts on one line with a "·", or on two lines when there's no room for one.
pub fn pair(first: &str, second: Option<String>, stacked: bool) -> String {
    match second {
        Some(second) if stacked => format!("{first}\n{second}"),
        Some(second) => format!("{first} · {second}"),
        None => first.to_owned(),
    }
}

/// Names as a sentence lists them: "Safari", "Safari and Chrome", "Safari, Chrome and Keynote".
/// Past `most` names, the rest are counted, never as "1 more", which is longer than a name:
/// "Safari, Chrome and 3 more".
pub fn names<S: AsRef<str>>(all: &[S], most: usize) -> String {
    let all: Vec<&str> = all.iter().map(AsRef::as_ref).collect();
    let most = most.max(2);
    match all.as_slice() {
        [] => String::new(),
        [one] => (*one).to_owned(),
        _ if all.len() > most => format!("{} and {} more", all[..most - 1].join(", "), all.len() - (most - 1)),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// A count in words, as a sentence has it: "one" to "nine", spelled, and above that the number.
pub fn spelled(n: usize) -> String {
    const WORDS: [&str; 10] = ["no", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"];
    WORDS.get(n).map_or_else(|| n.to_string(), |w| (*w).to_owned())
}

/// A count spelled at a sentence's start: "One", "Two", and 10 on as numerals.
pub fn spelled_first(n: usize) -> String {
    let word = spelled(n);
    let mut chars = word.chars();
    chars.next().map_or(String::new(), |c| c.to_uppercase().chain(chars).collect())
}

/// An estimate's size: whole megabytes, since "About 115.2 MB" claims a precision it hasn't got.
pub fn estimate(n: u64) -> String {
    if n >= 1_000_000_000 { rough_bytes(n) } else { format!("{} MB", ((n as f64 / 1e6).round() as u64).max(1)) }
}

/// A size where precision doesn't matter: `212 GB`, `4.6 GB`, `880.2 MB`.
pub fn rough_bytes(n: u64) -> String {
    if n >= 10_000_000_000 { format!("{:.0} GB", n as f64 / 1e9) } else if n >= 1_000_000_000 { format!("{:.1} GB", n as f64 / 1e9) } else { bytes(n) }
}
