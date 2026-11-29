//! The Settings window (⌘,): where new recordings go, the shortcut that records from any app,
//! and opening at login. What a take records as stays in the Record page's toolbar, where it's
//! chosen take by take; a row here leads there.

use crate::format;
use crate::login::{self, Login};
use crate::prefs::{Kind, Prefs};
use crate::ui::{COMMAND, DISPLAY, Look, POWER, TUNE, WAVE, srgb};
use rune::{Color, Cx, El, FileDialogOptions, Icon, Shortcut, ShortcutError, Tx, col, el, icon, row, text};
use rune_kit::{Button, ShortcutRecorder, ShortcutRecorderState, Switch};
use std::path::PathBuf;

pub const SIZE: (f32, f32) = (540.0, 502.0);

/// The title band the window's buttons sit in, as a toolbar-less window's: the buttons' top
/// edge, from the window's top-left (see `main`), centres them in it.
pub const TITLE_H: f32 = 48.0;
pub const LIGHTS: (f32, f32) = (16.0, 17.0);

/// The shortcut field: room for "Record shortcut" or four keycaps, no more.
const RECORDER_W: f32 = 116.0;

pub struct Settings {
    /// The main window's preferences, as it last sent them.
    pub prefs: Prefs,
    pub recorder: ShortcutRecorderState,
    pub login: Login,
    /// Why the last change didn't take, shown in place of the row's note.
    pub problem: Option<Problem>,
    /// The last write of the settings failed: why, said at the window's top until one lands.
    pub unsaved: Option<String>,
    /// How much taller than [`SIZE`] the window was made for what it holds (a save failure's
    /// words, a folder's reason), so nothing scrolls out of sight for them.
    grown: f32,
    /// Try Again's write is out: Some, with when the demo (which has no writer) fails it again,
    /// infinite until its first poll.
    retrying: Option<f64>,
    /// The failure stands after a Try Again: the card says it's still so.
    again: bool,
    demo: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    Folder(Kind, String),
    Login(String),
}

pub fn init() -> Settings {
    let demo = rune::is_headless() || rune::extra_args().iter().any(|a| a == "--demo");
    let prefs = if demo { Prefs::default() } else { crate::prefs::load() };
    let mut s = Settings { recorder: ShortcutRecorderState::new(prefs.shortcut()), prefs, login: Login::Off, problem: None, unsaved: None, grown: 0.0, retrying: None, again: false, demo };
    s.refresh();
    if demo {
        demo_case(&mut s);
    }
    s
}

/// `--settings-case moved|approval|dev|folder|unsaved`: the window with chosen folders, with
/// Open at Login turned off in System Settings or unavailable, with a folder a take couldn't
/// start in, or with settings that couldn't be written, for headless renders.
fn demo_case(s: &mut Settings) {
    let args = rune::extra_args();
    let case = args.iter().position(|a| a == "--settings-case").and_then(|i| args.get(i + 1)).map(String::as_str);
    match case {
        Some("moved") => {
            s.prefs.audio_folder = Some(crate::library::home().join("Dropbox").join("Recordings"));
            s.login = Login::On;
        }
        Some("approval") => s.login = Login::NeedsApproval,
        Some("dev") => s.login = Login::Unavailable,
        // A take couldn't start in a chosen folder: its row says why, as the alert's button opens it.
        Some("folder") => {
            let dir = crate::library::home().join("Dropbox").join("Recordings");
            s.prefs.audio_folder = Some(dir.clone());
            s.problem = Some(Problem::Folder(Kind::Audio, crate::engine::folder_failure(&dir, &std::io::Error::from(std::io::ErrorKind::PermissionDenied))));
        }
        Some("unsaved") => {
            s.prefs.audio_folder = Some(crate::library::home().join("Dropbox").join("Recordings"));
            s.unsaved = Some("The disk is full.".to_owned());
        }
        _ => {}
    }
}

impl Settings {
    /// Reads Login Items again: the user may have changed it in System Settings meanwhile.
    pub fn refresh(&mut self) {
        if !self.demo {
            self.login = login::status();
        }
    }

    /// A save failure's words, or none once a write lands. The answer to a Try Again is said
    /// aloud as well, as focus is still on the button that asked.
    pub fn set_unsaved(&mut self, why: Option<String>, tx: &mut Tx) {
        let answered = self.retrying.take().is_some();
        self.again = why.is_some() && (answered || self.again);
        if answered {
            let said = match &why {
                Some(why) => format!("Still couldn’t save settings. {why}"),
                None => "Settings saved".to_owned(),
            };
            tx.announce(said, rune::LiveRegion::Polite);
        }
        self.unsaved = why;
    }

    /// The demo has no writer: its Try Again fails again a moment later, as a full disk would.
    pub fn poll(&mut self, t: f64, tx: &mut Tx) -> bool {
        let Some(until) = self.retrying.filter(|_| self.demo) else { return false };
        if t >= until {
            let why = self.unsaved.clone();
            self.set_unsaved(why, tx);
            return true;
        }
        let until = if until.is_finite() { until } else { t + 1.2 };
        self.retrying = Some(until);
        tx.wake_after(std::time::Duration::from_secs_f64((until - t).max(0.05)));
        false
    }

    /// Try Again: the settings written again, the button saying so until the answer comes.
    fn retry(&mut self) {
        if self.retrying.is_some() {
            return;
        }
        self.retrying = Some(f64::INFINITY);
        if !self.demo {
            crate::update_main(|s, _| s.retry_prefs());
        }
    }

    fn set_folder(&mut self, kind: Kind, dir: Option<PathBuf>) {
        // The default folder is no choice at all: a later default follows the system.
        let dir = dir.filter(|d| *d != Prefs::default().folder(kind));
        // A new folder is a new try: what went wrong with the old one is no longer news.
        if matches!(&self.problem, Some(Problem::Folder(k, _)) if *k == kind) {
            self.problem = None;
        }
        match kind {
            Kind::Audio => self.prefs.audio_folder = dir.clone(),
            Kind::Screen => self.prefs.screen_folder = dir.clone(),
        }
        crate::update_main(move |s, _| {
            match kind {
                Kind::Audio => s.prefs.audio_folder = dir,
                Kind::Screen => s.prefs.screen_folder = dir,
            }
            // The folder the alert sent them here to fix is fixed: the alert has done its job.
            // One for the other kind's folder still stands.
            if s.alert.as_ref().is_some_and(|a| a.action == Some(crate::state::NoticeAction::Folder(kind))) {
                s.dismiss_alert();
            }
        });
    }

    fn toggle_login(&mut self) {
        // Waiting for approval shows as on, so switching it turns it off, as On does.
        let on = self.login == Login::Off;
        if self.demo {
            self.login = if on { Login::On } else { Login::Off };
            return;
        }
        match login::set(on) {
            Ok(now) => {
                self.login = now;
                self.problem = None;
            }
            Err(why) => self.problem = Some(Problem::Login(format!("Couldn’t change it: {why}"))),
        }
    }

    fn set_shortcut(&mut self, shortcut: Option<&Shortcut>) -> Result<(), ShortcutError> {
        crate::bind_shortcut(shortcut)?;
        let chord = shortcut.map(ToString::to_string).unwrap_or_default();
        self.prefs.shortcut = chord.clone();
        crate::update_main(move |s, _| s.set_shortcut(chord));
        Ok(())
    }
}

fn choose_folder(s: &mut Settings, tx: &mut Tx, kind: Kind) {
    let options = FileDialogOptions {
        title: match kind {
            Kind::Audio => "Where should audio recordings go?",
            Kind::Screen => "Where should screen recordings go?",
        }
        .into(),
        directory: Some(s.prefs.folder(kind)),
        ..FileDialogOptions::default()
    };
    tx.open_folder(options, move |s: &mut Settings, answer, _| match answer {
        Ok(Some(dir)) => {
            s.problem = None;
            s.set_folder(kind, Some(dir));
        }
        Ok(None) => {}
        Err(e) => s.problem = Some(Problem::Folder(kind, format!("Couldn’t show the folder picker: {}", e.0))),
    });
}

pub fn view(s: &Settings, cx: &mut Cx<Settings>) -> El {
    let l = Look::new(cx.system_dark(), cx.accent(), cx.is_reduced_motion());
    // On the raised groups a neutral button is a step lighter again in dark mode, as System
    // Settings draws it, rather than the page's colour sunk into the group.
    let mut kit = l.k.clone();
    if l.dark {
        kit.c.bg_button_neutral = srgb(0x3d, 0x3e, 0x42);
    }
    let k = &kit;
    cx.focus_ring(2.0, 2.0, l.ring);

    let folder = |kind: Kind| {
        let (key, title) = match kind {
            Kind::Audio => ("audio-folder", "Audio recordings"),
            Kind::Screen => ("screen-folder", "Screen recordings"),
        };
        let path = s.prefs.folder(kind);
        let custom = match kind {
            Kind::Audio => s.prefs.audio_folder.is_some(),
            Kind::Screen => s.prefs.screen_folder.is_some(),
        };
        let controls = row()
            .gap(8.0)
            .center_y()
            .children(custom.then(|| {
                // A push button like Change… beside it: one row, one kind of button.
                Button::new("Use Default")
                    .help(format!("Save to {}", format::tilde(&Prefs::default().folder(kind))))
                    .on_press(move |s: &mut Settings| s.set_folder(kind, None))
                    .build(k)
                    .press_on_return()
                    .key(format!("{key}-default"))
                    // Starts with the words on the button, for Voice Control.
                    .label(if kind == Kind::Audio { "Use Default Audio Folder" } else { "Use Default Screen Folder" })
            }))
            .child(
                Button::new("Change…")
                    .on_press_tx(move |s: &mut Settings, tx| choose_folder(s, tx, kind))
                    .build(k)
                    .press_on_return()
                    .key(format!("{key}-change"))
                    .label(format!("Change where {} go", title.to_lowercase())),
            );
        // A folder that failed still says which it is, with why in red under it.
        let shown = format::tilde(&path);
        let note = match &s.problem {
            Some(Problem::Folder(k, why)) if *k == kind => {
                let why = match why.strip_prefix(shown.as_str()) {
                    Some(rest) => format!("This folder{rest}"),
                    None => why.replace(shown.as_str(), "this folder"),
                };
                col().gap(2.0).min_w(0.0).child(path_line(&l, shown)).child(alarm(&l, &why))
            }
            _ => path_line(&l, shown),
        };
        let badge = match kind {
            Kind::Audio => badge(&WAVE, srgb(0xf2, 0x3d, 0x5c)),
            Kind::Screen => badge(&DISPLAY, srgb(0x1e, 0x88, 0xf7)),
        };
        setting(&l, key, badge, title, Some(note), controls).help(path.display().to_string())
    };

    // The kit draws keycaps in its muted ink, under 4.5:1 on their light fill; these read darker.
    let mut keys = k.clone();
    keys.c.text_muted = k.c.text_base;
    let shortcut = ShortcutRecorder::new("shortcut", &s.recorder, |s: &mut Settings| &mut s.recorder)
        .label("Start or stop recording")
        .width(RECORDER_W)
        .on_change(|s: &mut Settings, shortcut, _| s.set_shortcut(shortcut))
        .build(&keys);
    let shortcut_note = if s.recorder.shortcut().is_some() {
        "Works in any app, even with Medio hidden."
    } else {
        "None set. ⌘R records while Medio is in front."
    };

    let (login_note, login_action): (&str, Option<El>) = match s.login {
        Login::NeedsApproval => (
            "On, once you allow it in Login Items.",
            Some(
                Button::new("Open Login Items")
                    .on_press(|_: &mut Settings| login::open_settings())
                    .build(k)
                    .press_on_return()
                    .key("login-items"),
            ),
        ),
        Login::Unavailable => ("Only the installed Medio.app can open at login.", None),
        _ => ("Medio waits in the menu bar, ready to record.", None),
    };
    let login_note = match &s.problem {
        Some(Problem::Login(why)) => alarm(&l, why),
        _ => line(&l, login_note),
    };
    let login_control = row().gap(10.0).center_y().children(login_action).child(
        Switch::new(matches!(s.login, Login::On | Login::NeedsApproval))
            .label("Open at login")
            .hide_label()
            .disabled(s.login == Login::Unavailable)
            .on_toggle(|s: &mut Settings| s.toggle_login())
            .build(&l.switch),
    );

    // One kind a line, so "·" only ever parts one kind's facts.
    let audio = crate::ui::audio_label(&s.prefs.audio);
    let screen = format!("{} · {} fps", s.prefs.video.codec.label(), s.prefs.video.fps);
    let fact = |name: &str, value: String| {
        row()
            .gap(6.0)
            .role("text")
            // Read with commas, not "dot".
            .label(format!("{name}: {}", format::said(&value)))
            .child(text(name.to_owned()).font(k.ty.small).color(k.c.text_muted).w(42.0).a11y_hidden())
            .child(text(value).font(k.ty.small).color(k.c.text_base).truncate().min_w(0.0).a11y_hidden())
    };
    let quality = col().gap(1.0).child(fact("Audio", audio)).child(fact("Screen", screen));
    let show_quality = Button::new("Show in Record")
        .on_press(|_: &mut Settings| {
            crate::update_main(|s, tx| s.show_quality(tx));
            crate::show_window();
        })
        .build(k)
        .press_on_return()
        .key("quality-show")
        // Named as it reads, so Voice Control's "Click Show in Record" finds it; the row's own
        // label says what it shows.
        .label("Show in Record")
        .description("Opens format and quality on the Record page of Medio’s window");

    let body = col()
        .key("settings")
        .w_full()
        .grow(1.0)
        // Sized to fit, but a long reason in a row could take more: then it scrolls, not clips.
        .min_h(0.0)
        .scroll(rune::ScrollSpec::default())
        .scroll_fade(rune::ScrollFade::strength(12.0))
        .px(24.0)
        .pt(4.0)
        .pb(24.0)
        .gap(8.0)
        .children(s.unsaved.as_ref().map(|why| unsaved(&l, k, s, why)))
        .child(heading(&l, "Recordings"))
        .child(group(&l, vec![
            folder(Kind::Audio),
            folder(Kind::Screen),
            setting(&l, "quality", badge(&TUNE, srgb(0x8e, 0x5c, 0xf7)), "Format and quality", Some(quality), show_quality),
        ]))
        // A sentence a line, so neither splits "Audio and Screen" across the break.
        .child({
            const NOTE: [&str; 2] = ["New recordings go to these folders, and ones already made stay where they are.", "Audio and Screen each keep their own format and quality."];
            col().key("folders-note").px(4.0).mb(12.0).role("text").label(NOTE.join(" ")).children(NOTE.map(|line| text(line).font(k.ty.small).color(k.c.text_muted).wrap().a11y_hidden()))
        })
        .child(heading(&l, "Shortcut"))
        .child(group(&l, vec![setting(&l, "shortcut-row", badge(&COMMAND, srgb(0x7d, 0x80, 0x88)), "Start or stop recording", Some(line(&l, shortcut_note)), shortcut)]))
        .child(el().h(4.0))
        .child(heading(&l, "Startup"))
        // The window fits what it holds: taller by what a save failure's words or a folder's reason
        // take, the margin under the last group kept, and its own size again once they go.
        .child(group(&l, vec![setting(&l, "login", badge(&POWER, srgb(0x2f, 0xb9, 0x54)), "Open at login", Some(login_note), login_control)]).on_layout_tx(|s: &mut Settings, r, tx| {
            let more = (r[1] + r[3] + 24.0 - SIZE.1).max(0.0).round();
            if (more - s.grown).abs() >= 1.0 {
                s.grown = more;
                tx.resize_window((SIZE.0, SIZE.1 + more));
            }
        }));

    col()
        .key("settings-window")
        .w_full()
        .h_full()
        // As System Settings: the groups are raised off a window a step darker in light mode.
        .fill(if l.dark { k.c.bg_base } else { l.well })
        .role("main")
        .label("Medio Settings")
        // The window's title, in the band its buttons sit in, which moves the window; for
        // VoiceOver's headings rotor it heads the groups' headings.
        .child(
            row()
                .key("settings-title")
                .w_full()
                .h(TITLE_H)

                .center()
                .window_drag()
                .child(text("Settings").font(k.ty.ui_medium).color(k.c.text_base).role("heading").level(1).label("Medio Settings")),
        )
        .child(body)
        // Back from System Settings, where approval happens: read Login Items again.
        .on_window_focus(|s: &mut Settings, focused, _| {
            if focused {
                s.refresh();
            }
        })
}

/// Settings that couldn't be written, above them all for as long as it lasts: what's shown is
/// what Medio uses, but only until it quits. Try Again writes them again; while that write is
/// out it reads "Retrying…", dimmed but still focused, in the room either word needs, and a
/// failure after it says it's still so.
fn unsaved(l: &Look, k: &rune_kit::Kit, s: &Settings, why: &str) -> El {
    let words = format!("{}. These changes apply until Medio quits.", why.trim_end_matches('.'));
    let title = if s.again { "Still couldn’t save settings" } else { "Couldn’t save settings" };
    let pending = s.retrying.is_some();
    let fill = if l.dark { srgb(0x2a, 0x2b, 0x2e) } else { rune::Color::WHITE };
    // Pending, it can't be pressed, but its word is what says the write is out: its label's ink
    // a little faded, as a disabled control's is, but kept at 4.5:1 or more on the button,
    // rather than the whole button dimmed past reading.
    let retry = Button::new("Try Again").help(if pending { "Saving Medio’s settings again…" } else { "Save Medio’s settings again" }).label_with(move |style, color| {
        let size = |t: &str| rune::text::measure(t, &[], style, None);
        let ((a, h), (b, _)) = (size("Try Again"), size("Retrying…"));
        let word = |t: &'static str, ink, on: bool| row().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).justify_center().center_y().child(text(t).font(style).color(ink).opacity(if on { 1.0 } else { 0.0 }));
        el().size(a.max(b).ceil(), h.ceil()).child(word("Try Again", color, !pending)).child(word("Retrying…", color.alpha(0.72), pending))
    });
    let retry = if pending { retry.build(k).label("Retrying…").aria_disabled(true).description("Saving Medio’s settings again") } else { retry.on_press(|s: &mut Settings| s.retry()).build(k).press_on_return().label("Try Again").description("Saves Medio’s settings again") };
    l.card()
        .key("settings-unsaved")
        .fill(fill)
        .clip_rounded(l.k.radius.lg)
        .mb(12.0)
        .child(
            row()
                .w_full()
                .min_h(54.0)
                .px(14.0)
                .py(10.0)
                .gap(16.0)
                .center_y()
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        // An alert when it first stands; after a Try Again that failed, the
                        // announcement says so, once, and the card isn't a second voice for it.
                        .role(if s.again { "group" } else { "alert" })
                        .label(format!("{title}. {words}"))
                        .child(text(title).font(k.ty.ui).color(k.c.text_strong).a11y_hidden())
                        .child(text(words).font(k.ty.small).color(l.red_text).wrap().a11y_hidden()),
                )
                .child(retry.key("settings-retry")),
        )
}

/// A row's note: wraps.
fn line(l: &Look, note: &str) -> El {
    text(note.to_owned()).font(l.k.ty.small).color(l.k.c.text_muted).wrap()
}

/// A folder: one line; the row's tooltip has it whole.
fn path_line(l: &Look, path: String) -> El {
    text(path).font(l.k.ty.small).color(l.k.c.text_muted).truncate().min_w(0.0)
}

/// What went wrong, where the note was.
fn alarm(l: &Look, why: &str) -> El {
    text(why.to_owned()).key("settings-problem").role("alert").font(l.k.ty.small).color(l.red_text).wrap()
}

fn heading(l: &Look, title: &str) -> El {
    text(title.to_owned()).role("heading").level(2).font(l.k.ty.small_medium).color(l.k.c.text_muted).px(4.0)
}

/// Rows in one rounded group, a hairline between each, as System Settings draws them: lighter
/// than the window in both modes (white 5% over it in dark mode, white in light).
fn group(l: &Look, rows: Vec<El>) -> El {
    let (fill, line) = if l.dark { (srgb(0x2a, 0x2b, 0x2e), srgb(0x3a, 0x3b, 0x3e)) } else { (rune::Color::WHITE, l.card_line) };
    let mut g = l.card().fill(fill).clip_rounded(l.k.radius.lg);
    let n = rows.len();
    for (i, r) in rows.into_iter().enumerate() {
        g = g.child(r);
        if i + 1 < n {
            g = g.child(row().w_full().pl(50.0).pr(14.0).child(el().h(1.0).grow(1.0).fill(line)));
        }
    }
    g
}

/// A row's icon, as System Settings marks its rows: a white glyph on a tile of the row's colour,
/// a touch lighter at the top.
fn badge(glyph: &'static Icon, tint: Color) -> El {
    let lift = Color { r: tint.r + (1.0 - tint.r) * 0.16, g: tint.g + (1.0 - tint.g) * 0.16, b: tint.b + (1.0 - tint.b) * 0.16, a: 1.0 };
    col()
        .size(26.0, 26.0)

        .radius(7.0)
        .fill(tint)
        .clip_rounded(7.0)
        .child(el().pin(Some(0.0), Some(0.0), Some(0.0), None).h(13.0).fill(lift.alpha(0.5)))
        .child(row().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).center().child(icon(glyph, 16.0).color(Color::WHITE)))
        .a11y_hidden()
}

/// Its icon, a title and a line under it on the left, its control on the right.
fn setting(l: &Look, key: &str, badge: El, title: &str, note: Option<El>, control: El) -> El {
    let k = &l.k;
    row()
        .key(key.to_owned())
        .w_full()
        .min_h(56.0)
        .pl(12.0)
        .pr(14.0)
        .py(10.0)
        .gap(12.0)
        .center_y()
        // The icon stays level with the title when a note runs to more lines.
        .child(col().self_start().pt(1.0).child(badge))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text(title.to_owned()).font(k.ty.ui_medium).color(k.c.text_strong))
                .children(note),
        )
        .child(row().ml(4.0).child(control))
}
