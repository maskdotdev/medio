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
glyph!(APPS, "medio-apps", r#"<rect x="2.75" y="2.75" width="4.25" height="4.25" rx="1.2" stroke="currentColor" stroke-width="1.15" fill="none"/><rect x="9" y="2.75" width="4.25" height="4.25" rx="1.2" stroke="currentColor" stroke-width="1.15" fill="none"/><rect x="2.75" y="9" width="4.25" height="4.25" rx="1.2" stroke="currentColor" stroke-width="1.15" fill="none"/><rect x="9" y="9" width="4.25" height="4.25" rx="1.2" stroke="currentColor" stroke-width="1.15" fill="none"/>"#);
glyph!(PLAY, "medio-play", r#"<path d="M5 3.45V12.55C5 13 5.48 13.27 5.86 13.03L13.03 8.48C13.38 8.26 13.38 7.74 13.03 7.52L5.86 2.97C5.48 2.73 5 3 5 3.45Z" fill="currentColor"/>"#);
glyph!(PAUSE, "medio-pause", r#"<rect x="3.75" y="2.75" width="3" height="10.5" rx="1" fill="currentColor"/><rect x="9.25" y="2.75" width="3" height="10.5" rx="1" fill="currentColor"/>"#);
glyph!(BACK, "medio-back-15", r#"<path d="M3.6 8.6A4.6 4.6 0 1 0 5.2 4.4" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" fill="none"/><path d="M5.6 2.2L5.1 4.6L7.5 5.1" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#);
glyph!(FORWARD, "medio-forward-15", r#"<path d="M12.4 8.6A4.6 4.6 0 1 1 10.8 4.4" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" fill="none"/><path d="M10.4 2.2L10.9 4.6L8.5 5.1" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#);
glyph!(TRASH, "medio-trash", r#"<path d="M3 4.6H13M6.4 4.6V3.1H9.6V4.6M4.4 4.6L5 13H11L11.6 4.6M6.9 7V10.7M9.1 7V10.7" stroke="currentColor" stroke-width="1.15" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#);
glyph!(REVEAL, "medio-reveal", r#"<path d="M2.5 4.4C2.5 3.88 2.92 3.5 3.4 3.5H6.2L7.5 4.9H12.6C13.12 4.9 13.5 5.3 13.5 5.8V11.6C13.5 12.12 13.1 12.5 12.6 12.5H3.4C2.9 12.5 2.5 12.1 2.5 11.6Z" stroke="currentColor" stroke-width="1.15" stroke-linejoin="round" fill="none"/><path d="M8 7.2V10.6M6.5 9.2L8 10.7L9.5 9.2" stroke="currentColor" stroke-width="1.15" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#);
glyph!(WARNING, "medio-warning", r#"<path d="M7.13 2.75C7.52 2.08 8.48 2.08 8.87 2.75L13.86 11.4C14.25 12.07 13.77 12.9 13 12.9H3C2.23 12.9 1.75 12.07 2.14 11.4Z" stroke="currentColor" stroke-width="1.15" stroke-linejoin="round" fill="none"/><path d="M8 6.1V8.9" stroke="currentColor" stroke-width="1.25" stroke-linecap="round"/><circle cx="8" cy="10.85" r="0.75" fill="currentColor"/>"#);
glyph!(SHIELD, "medio-shield", r#"<path d="M8 2.3L12.8 4V7.6C12.8 10.5 10.8 12.8 8 13.7C5.2 12.8 3.2 10.5 3.2 7.6V4Z" stroke="currentColor" stroke-width="1.15" stroke-linejoin="round" fill="none"/><path d="M6 8L7.5 9.4L10.2 6.6" stroke="currentColor" stroke-width="1.15" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#);
glyph!(SHARE, "medio-share", r#"<path d="M8 2.5V9.5M5.2 5.1L8 2.3L10.8 5.1M4 8V12.4C4 12.9 4.4 13.3 4.9 13.3H11.1C11.6 13.3 12 12.9 12 12.4V8" stroke="currentColor" stroke-width="1.15" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#);
glyph!(CIRCLE, "medio-circle", r#"<circle cx="8" cy="8" r="5.6" stroke="currentColor" stroke-width="1.1" fill="none"/>"#);
