//! Medio's glyphs, drawn on a 16 point grid in `currentColor`.

use rune::Icon;

macro_rules! glyph {
    ($id:ident, $name:literal, $body:literal) => {
        pub static $id: Icon = Icon { name: $name, view: 16.0, body: $body };
    };
}

glyph!(RECORD, "medio-record", r#"<circle cx="8" cy="8" r="5.6" stroke="currentColor" stroke-width="1.2" fill="none"/><circle cx="8" cy="8" r="2.8" fill="currentColor"/>"#);
glyph!(LIBRARY, "medio-library", r#"<path d="M3 6V10M5.5 3.5V12.5M8 5.5V10.5M10.5 4V12M13 6.5V9.5" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" fill="none"/>"#);
glyph!(DISPLAY, "medio-display", r#"<rect x="2.25" y="2.75" width="11.5" height="8" rx="1.6" stroke="currentColor" stroke-width="1.2" fill="none"/><path d="M5.75 13.25H10.25M8 10.75V13.25" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/>"#);
glyph!(AREA, "medio-area", r#"<path d="M2.6 5.6V4.1C2.6 3.27 3.27 2.6 4.1 2.6H5.6M10.4 2.6H11.9C12.73 2.6 13.4 3.27 13.4 4.1V5.6M13.4 10.4V11.9C13.4 12.73 12.73 13.4 11.9 13.4H10.4M5.6 13.4H4.1C3.27 13.4 2.6 12.73 2.6 11.9V10.4" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" fill="none"/><rect x="5.6" y="5.6" width="4.8" height="4.8" rx="1" stroke="currentColor" stroke-width="1.15" stroke-dasharray="1.4 1.1" fill="none"/>"#);
glyph!(MIC, "medio-mic", r#"<rect x="5.75" y="1.75" width="4.5" height="7.75" rx="2.25" stroke="currentColor" stroke-width="1.2" fill="none"/><path d="M3.5 7.5C3.5 9.99 5.51 12 8 12C10.49 12 12.5 9.99 12.5 7.5M8 12V14.25M5.75 14.25H10.25" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" fill="none"/>"#);
glyph!(APPS, "medio-apps", r#"<rect x="2.75" y="2.75" width="4.25" height="4.25" rx="1.2" stroke="currentColor" stroke-width="1.15" fill="none"/><rect x="9" y="2.75" width="4.25" height="4.25" rx="1.2" stroke="currentColor" stroke-width="1.15" fill="none"/><rect x="2.75" y="9" width="4.25" height="4.25" rx="1.2" stroke="currentColor" stroke-width="1.15" fill="none"/><rect x="9" y="9" width="4.25" height="4.25" rx="1.2" stroke="currentColor" stroke-width="1.15" fill="none"/>"#);
glyph!(PLAY, "medio-play", r#"<path d="M5 3.45V12.55C5 13 5.48 13.27 5.86 13.03L13.03 8.48C13.38 8.26 13.38 7.74 13.03 7.52L5.86 2.97C5.48 2.73 5 3 5 3.45Z" fill="currentColor"/>"#);
glyph!(PAUSE, "medio-pause", r#"<rect x="3.75" y="2.75" width="3" height="10.5" rx="1" fill="currentColor"/><rect x="9.25" y="2.75" width="3" height="10.5" rx="1" fill="currentColor"/>"#);
glyph!(BACK, "medio-back-15", r#"<path d="M3.6 8.6A4.6 4.6 0 1 0 5.2 4.4" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" fill="none"/><path d="M5.6 2.2L5.1 4.6L7.5 5.1" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#);
glyph!(FORWARD, "medio-forward-15", r#"<path d="M12.4 8.6A4.6 4.6 0 1 1 10.8 4.4" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" fill="none"/><path d="M10.4 2.2L10.9 4.6L8.5 5.1" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#);
glyph!(TRASH, "medio-trash", r#"<path d="M3 4.6H13M6.4 4.6V3.1H9.6V4.6M4.4 4.6L5 13H11L11.6 4.6M6.9 7V10.7M9.1 7V10.7" stroke="currentColor" stroke-width="1.15" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#);
glyph!(REVEAL, "medio-folder", r#"<path d="M2.5 4.4C2.5 3.88 2.92 3.5 3.4 3.5H6.2L7.5 4.9H12.6C13.12 4.9 13.5 5.3 13.5 5.8V11.6C13.5 12.12 13.1 12.5 12.6 12.5H3.4C2.9 12.5 2.5 12.1 2.5 11.6Z" stroke="currentColor" stroke-width="1.15" stroke-linejoin="round" fill="none"/><path d="M2.5 6.6H13.5" stroke="currentColor" stroke-width="1.15"/>"#);
// Show in Finder's folder with a plus: Move Again, into the folder, as macOS's folder.badge.plus.
glyph!(MOVE_IN, "medio-folder-in", r#"<path d="M2.5 4.4C2.5 3.88 2.92 3.5 3.4 3.5H6.2L7.5 4.9H12.6C13.12 4.9 13.5 5.3 13.5 5.8V11.6C13.5 12.12 13.1 12.5 12.6 12.5H3.4C2.9 12.5 2.5 12.1 2.5 11.6Z" stroke="currentColor" stroke-width="1.15" stroke-linejoin="round" fill="none"/><path d="M8 7.2V10.8M6.2 9H9.8" stroke="currentColor" stroke-width="1.15" stroke-linecap="round"/>"#);
// Check Again, for a take whose disk isn't answering: a turn, as macOS's arrow.clockwise.
glyph!(AGAIN, "medio-again", r#"<path d="M11.98 6A4.6 4.6 0 1 1 8 3.7" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" fill="none"/><path d="M6.6 2L8.3 3.7L6.6 5.4" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#);
// Copy's answer, in its place for a moment: the file is on the pasteboard.
glyph!(CHECK, "medio-check", r#"<path d="M3.6 8.5L6.6 11.4L12.4 4.9" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#);
glyph!(WARNING, "medio-warning", r#"<path d="M7.13 2.75C7.52 2.08 8.48 2.08 8.87 2.75L13.86 11.4C14.25 12.07 13.77 12.9 13 12.9H3C2.23 12.9 1.75 12.07 2.14 11.4Z" stroke="currentColor" stroke-width="1.15" stroke-linejoin="round" fill="none"/><path d="M8 6.1V8.9" stroke="currentColor" stroke-width="1.25" stroke-linecap="round"/><circle cx="8" cy="10.85" r="0.75" fill="currentColor"/>"#);
glyph!(SHIELD, "medio-shield", r#"<path d="M8 2.3L12.8 4V7.6C12.8 10.5 10.8 12.8 8 13.7C5.2 12.8 3.2 10.5 3.2 7.6V4Z" stroke="currentColor" stroke-width="1.15" stroke-linejoin="round" fill="none"/><path d="M6 8L7.5 9.4L10.2 6.6" stroke="currentColor" stroke-width="1.15" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#);
// A question waiting for the user's word, as macOS's questionmark.circle.
glyph!(QUESTION, "medio-question", r#"<circle cx="8" cy="8" r="5.6" stroke="currentColor" stroke-width="1.15" fill="none"/><path d="M6.35 6.45C6.35 5.5 7.1 4.8 8.05 4.8C9 4.8 9.7 5.45 9.7 6.3C9.7 7.55 8 7.65 8 8.85" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" fill="none"/><circle cx="8" cy="10.95" r="0.72" fill="currentColor"/>"#);
glyph!(CIRCLE, "medio-circle", r#"<circle cx="8" cy="8" r="5.6" stroke="currentColor" stroke-width="1.1" fill="none"/>"#);
glyph!(WAVE, "medio-wave", r#"<path d="M2.5 7V9M5 4.5V11.5M7.5 2.75V13.25M10 5.5V10.5M12.5 6.75V9.25" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" fill="none"/>"#);
glyph!(TUNE, "medio-tune", r#"<path d="M2.75 4.75H8.5M11.5 4.75H13.25M2.75 11.25H4.5M7.5 11.25H13.25" stroke="currentColor" stroke-width="1.15" stroke-linecap="round" fill="none"/><circle cx="10" cy="4.75" r="1.6" stroke="currentColor" stroke-width="1.15" fill="none"/><circle cx="6" cy="11.25" r="1.6" stroke="currentColor" stroke-width="1.15" fill="none"/>"#);
glyph!(MOVIE, "medio-movie", r#"<rect x="2.25" y="3.25" width="11.5" height="9.5" rx="1.8" stroke="currentColor" stroke-width="1.15" fill="none"/><path d="M6.9 6.1V9.9C6.9 10.15 7.17 10.3 7.38 10.17L10.38 8.27C10.58 8.15 10.58 7.85 10.38 7.73L7.38 5.83C7.17 5.7 6.9 5.85 6.9 6.1Z" fill="currentColor"/>"#);
glyph!(CHEVRON_LEFT, "medio-chevron-left", r#"<path d="M9.75 3.5L5.25 8L9.75 12.5" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#);
// Trim: open scissors, as macOS's scissors, their blades crossing over the take.
glyph!(SCISSORS, "medio-scissors", r#"<circle cx="4.5" cy="4.5" r="1.9" stroke="currentColor" stroke-width="1.15" fill="none"/><circle cx="4.5" cy="11.5" r="1.9" stroke="currentColor" stroke-width="1.15" fill="none"/><path d="M6.1 5.6L13.5 11.2M6.1 10.4L13.5 4.8" stroke="currentColor" stroke-width="1.15" stroke-linecap="round" fill="none"/>"#);
// Speed: a gauge, its needle well past the middle, as macOS's gauge.with.needle.
glyph!(SPEED, "medio-speed", r#"<path d="M2.9 11.7A5.7 5.7 0 1 1 13.1 11.7" stroke="currentColor" stroke-width="1.15" stroke-linecap="round" fill="none"/><path d="M8 9.1L10.9 5.9" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" fill="none"/><circle cx="8" cy="9.1" r="1.15" fill="currentColor"/>"#);
// Size: two arrows drawn in from opposite corners, as macOS's arrow.down.right.and.arrow.up.left.
glyph!(SHRINK, "medio-shrink", r#"<path d="M13 3L9.4 6.6M9.4 3.9V6.6H12.1M3 13L6.6 9.4M3.9 9.4H6.6V12.1" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#);
glyph!(PENCIL, "medio-pencil", r#"<path d="M10.2 3.3L12.7 5.8L6 12.5L3.1 12.9L3.5 10Z" stroke="currentColor" stroke-width="1.15" stroke-linejoin="round" fill="none"/><path d="M9 4.5L11.5 7" stroke="currentColor" stroke-width="1.15"/>"#);
glyph!(COPY, "medio-copy", r#"<rect x="5.25" y="5.25" width="8" height="8" rx="1.6" stroke="currentColor" stroke-width="1.15" fill="none"/><path d="M10.75 5.25V4.35C10.75 3.47 10.03 2.75 9.15 2.75H4.35C3.47 2.75 2.75 3.47 2.75 4.35V9.15C2.75 10.03 3.47 10.75 4.35 10.75H5.25" stroke="currentColor" stroke-width="1.15" fill="none"/>"#);
glyph!(CLOSE, "medio-close", r#"<path d="M4.5 4.5L11.5 11.5M11.5 4.5L4.5 11.5" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" fill="none"/>"#);
glyph!(LOCK, "medio-lock", r#"<rect x="3.5" y="7" width="9" height="6.5" rx="1.6" stroke="currentColor" stroke-width="1.15" fill="none"/><path d="M5.5 7V5.2C5.5 3.8 6.6 2.75 8 2.75C9.4 2.75 10.5 3.8 10.5 5.2V7" stroke="currentColor" stroke-width="1.15" fill="none"/>"#);
glyph!(CHEVRON_RIGHT, "medio-chevron-right", r#"<path d="M6.25 3.5L10.75 8L6.25 12.5" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#);
glyph!(REMOVE, "medio-remove", r#"<circle cx="8" cy="8" r="5.6" stroke="currentColor" stroke-width="1.15" fill="none"/><path d="M5.5 8H10.5" stroke="currentColor" stroke-width="1.15" stroke-linecap="round"/>"#);
glyph!(SEARCH, "medio-search", r#"<circle cx="7" cy="7" r="4.25" stroke="currentColor" stroke-width="1.2" fill="none"/><path d="M10.2 10.2L13.25 13.25" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/>"#);
// Settings' shortcut row: the Command key, as macOS's command.
glyph!(COMMAND, "medio-command", r#"<path d="M6 6H10V10H6Z M6 6H4.5A1.5 1.5 0 1 1 6 4.5V6 M10 6V4.5A1.5 1.5 0 1 1 11.5 6H10 M10 10H11.5A1.5 1.5 0 1 1 10 11.5V10 M6 10V11.5A1.5 1.5 0 1 1 4.5 10H6" stroke="currentColor" stroke-width="1.15" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#);
// Settings' Open at Login row, as macOS's power.
glyph!(POWER, "medio-power", r#"<path d="M8 2.6V7.6" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" fill="none"/><path d="M5.2 4.4A4.6 4.6 0 1 0 10.8 4.4" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" fill="none"/>"#);
