//! Control Center panels share Music's design units and bottom anchor.
//! All pointer events use the inverse of the same transform used for painting.
use super::{
    rail::{self, WIDTH},
    *,
};
use crate::home::native::{ellipsized, short_label, tab_label};
use cairo::Error;
use std::f64::consts::TAU;

pub(in crate::home) const ROWS: usize = 4;
pub(super) const WHITE: (f64, f64, f64) = (0.98, 0.99, 1.);
pub(super) const DIM: (f64, f64, f64) = (0.74, 0.78, 0.85);
const GREEN: (f64, f64, f64) = (0.38, 0.95, 0.72);
const RED: (f64, f64, f64) = (1., 0.66, 0.64);
pub(super) const EDIT: f64 = 373.;
pub(super) const SHORTCUTS: f64 = 480.;
const POWER: f64 = 543.;
const CAPTURE: f64 = 449.;
const GALLERY: f64 = 708.;
pub(in crate::home) const BLUETOOTH: f64 = 648.;

pub(in crate::home) fn local(layout: Layout, h: f64, x: f64, y: f64) -> (f64, f64) {
    let (ox, oy, s) = rail::frame(layout, h);
    ((x - ox) / s, (y - oy) / s)
}
pub(super) fn begin(cr: &Context, layout: Layout, h: f64) -> Result<(), Error> {
    let (x, y, s) = rail::frame(layout, h);
    cr.save()?;
    cr.translate(x, y);
    cr.scale(s, s);
    Ok(())
}
pub(in crate::home) fn row(i: usize) -> Rect {
    Rect(7., 114. + i as f64 * 98., 982., 80.)
}
pub(in crate::home) fn tile(cr: &Context, home: &Home, rect: Rect, focus: bool, r: f64) -> Result<(), Error> {
    let Rect(x, y, w, h) = rect;
    let alpha = if focus {
        0.24
    } else if home.high_contrast {
        0.15
    } else {
        0.093
    };
    let tint = LinearGradient::new(x, y, x + w * 0.65, y + h);
    tint.add_color_stop_rgba(0., 0.82, 0.89, 1., alpha);
    tint.add_color_stop_rgba(1., 0.85, 0.91, 1., alpha * 0.50);
    crate::home::rounded(cr, x, y, w, h, r);
    cr.set_source(&tint)?;
    cr.fill()?;
    if focus {
        home.focus_ring(cr, Rect(x - 5., y - 5., w + 10., h + 10.), r + 5.)?;
    }
    Ok(())
}
pub(super) fn footer(cr: &Context, h: f64, title: &str, help: &str) -> Result<(), Error> {
    cr.set_source_rgba(1., 1., 1., 0.27);
    cr.rectangle(0., h - 122., WIDTH, 1.3);
    cr.fill()?;
    short_label(cr, title, (3., h - 62.), WIDTH - 6., 28., 640);
    ellipsized(cr, help, (3., h - 25.), WIDTH - 6., 23., 450, 0.79);
    Ok(())
}
fn stepper(right: bool, rect: Rect) -> Rect {
    let Rect(x, y, w, h) = rect;
    Rect(x + w - if right { 74. } else { 146. }, y, 70., h)
}
pub(super) fn power_rect(index: usize) -> Rect {
    Rect(7. + index as f64 * 251., 118., 229., 229.)
}
pub(super) fn create_rect(index: usize) -> Rect {
    Rect(7. + index as f64 * 167., 116., 147., 147.)
}
const TRACK_X: f64 = 489.;
const TRACK_WIDTH: f64 = 225.;
pub(super) fn volume_at(kind: Audio, x: f64, rect: Rect) -> Option<u16> {
    let offset = x - rect.0 - TRACK_X;
    (-9. ..=TRACK_WIDTH + 9.)
        .contains(&offset)
        .then(|| ((offset / TRACK_WIDTH).clamp(0., 1.) * f64::from(kind.limit())).round() as u16)
}
pub(super) fn levels(x: f64, y: f64, rect: Rect) -> Keysym {
    if stepper(true, rect).contains(x, y) {
        Keysym::Right
    } else if stepper(false, rect).contains(x, y) {
        Keysym::Left
    } else {
        Keysym::Return
    }
}

fn audio_row(cr: &Context, rect: Rect, kind: Audio, d: &crate::home::services::Device) -> Result<(), Error> {
    let Rect(x, y, _, _) = rect;
    let cy = y + 40.;
    if d.default {
        cr.arc(x + 37., cy, 10., 0., TAU);
        cr.set_source_rgb(GREEN.0, GREEN.1, GREEN.2);
        cr.fill()?;
    } else {
        cr.arc(x + 37., cy, 9., 0., TAU);
        cr.set_line_width(2.);
        cr.set_source_rgba(1., 1., 1., 0.55);
        cr.stroke()?;
    }
    short_label(cr, &d.name, (x + 68., cy + 9.), 400., 26., 540);
    let value = if d.muted {
        "Muted".into()
    } else {
        format!("{}%", d.volume)
    };
    label(
        cr,
        &value,
        (x + 823., cy + 9.),
        24.,
        530,
        if d.muted { RED } else { WHITE },
        Align::Right,
    );
    let thumb = crate::home::status::volume_bar(
        cr, Rect(x + TRACK_X, cy - 3., TRACK_WIDTH, 6.), kind, d.volume, d.muted,
    )?;
    if !d.muted {
        cr.arc(thumb, cy, 8., 0., TAU);
        cr.set_source_rgb(1., 1., 1.);
        cr.fill()?;
    }
    for right in [false, true] {
        let Rect(left, _, w, _) = stepper(right, rect);
        let cx = left + w / 2.;
        cr.arc(cx, cy, 24., 0., TAU);
        cr.set_source_rgba(1., 1., 1., 0.12);
        cr.fill()?;
        tab_label(cr, if right { "+" } else { "−" }, (cx, cy), 31., 500, WHITE);
    }
    Ok(())
}

fn toggle(cr: &Context, x: f64, y: f64, on: bool) -> Result<(), Error> {
    Rect(x, y - 17., 66., 34.).fill(
        cr,
        17.,
        if on {
            (0.23, 0.8, 0.56, 1.)
        } else {
            (1., 1., 1., 0.26)
        },
    )?;
    cr.arc(x + if on { 49. } else { 17. }, y, 13., 0., TAU);
    cr.set_source_rgb(1., 1., 1.);
    cr.fill()
}

impl Home {
    pub(super) fn sheet_height(&self) -> f64 {
        if self.guide_device_open() {
            return BLUETOOTH;
        }
        if self.control_power.is_some() {
            return POWER;
        }
        if self.editing_dock.is_some() {
            return EDIT;
        }
        match self.control_panel {
            Some(Panel::Create) if self.share_draft.is_some() => SHORTCUTS,
            Some(Panel::Create) => CAPTURE,
            Some(Panel::Gallery) => GALLERY,
            Some(panel) => rail::HEIGHT - 98. * (ROWS - self.panel_rows(panel).clamp(1, ROWS)) as f64,
            None => rail::HEIGHT,
        }
    }

    pub(super) fn heading(
        &mut self,
        cr: &Context,
        icon: &str,
        title: &str,
        status: &str,
    ) -> Result<(), Error> {
        if icon == Control::Profile.icon() && self.profile != self.asset(icon) {
            if let Some(photo) = self.art(&self.profile.clone()) {
                cr.save()?;
                cr.arc(40., 49., 39., 0., TAU);
                cr.clip();
                crate::home::image(cr, &photo, (1., 10., 78., 78.), true)?;
                cr.restore()?;
            } else {
                self.icon(cr, icon, (8., 17., 64., 64.))?;
            }
        } else {
            self.icon(cr, icon, (8., 17., 64., 64.))?;
        }
        short_label(cr, title, (99., 61.), 640., 35., 680);
        label(cr, status, (988., 57.), 22., 490, DIM, Align::Right);
        Ok(())
    }

    pub(super) fn paint_sheet(&mut self, cr: &Context, layout: Layout) -> Result<(), Error> {
        let h = self.sheet_height();
        begin(cr, layout, h)?;
        if let Some(index) = self.control_power {
            self.paint_power(cr, index)?;
        } else if self.guide_device_open() {
            self.heading(cr, Control::Accessories.icon(), "Bluetooth Accessories", "")?;
            self.paint_guide_devices(cr)?;
        } else if self.editing_dock.is_some() {
            self.paint_dock_editor(cr)?;
        } else if let Some(panel) = self.control_panel {
            match panel {
                Panel::Create => {
                    if let Some(draft) = self.share_draft {
                        self.paint_shortcuts(cr, draft)?;
                    } else {
                        self.paint_create(cr)?;
                    }
                }
                Panel::Gallery => self.paint_capture_gallery(cr)?,
                _ => self.paint_rows(cr, panel, h)?,
            }
        }
        cr.restore()
    }

    fn paint_rows(&mut self, cr: &Context, panel: Panel, h: f64) -> Result<(), Error> {
        let count = self.panel_rows(panel);
        let selected = self.control_row.min(count.saturating_sub(1));
        let (item, title) = match panel {
            Panel::Audio(Audio::Output) => (Control::Sound, "Sound"),
            Panel::Audio(Audio::Input) => (Control::Microphone, "Microphone"),
            Panel::Profile => (Control::Profile, "Profile"),
            Panel::Accessories => (Control::Accessories, "Accessories"),
            Panel::Notifications => (Control::Notifications, "Notifications"),
            _ => unreachable!(),
        };
        let status = match panel {
            Panel::Notifications => match count - 1 {
                0 => String::new(),
                1 => "1 notification".into(),
                n => format!("{n} notifications"),
            },
            Panel::Accessories if self.devices.count > 0 => self
                .status
                .battery
                .map(|p| format!("Battery  {p}%"))
                .unwrap_or_default(),
            _ if count > 1 => format!("{}  /  {count}", selected + 1),
            _ => String::new(),
        };
        self.heading(cr, item.icon(), title, &status)?;
        if count == 0 {
            tab_label(
                cr,
                if panel == Panel::Audio(Audio::Input) {
                    "No microphones detected"
                } else {
                    "No audio outputs detected"
                },
                (WIDTH / 2., 153.),
                28.,
                500,
                DIM,
            );
            return footer(
                cr,
                h,
                "No devices available",
                self.control_message
                    .as_deref()
                    .unwrap_or("Connect a device or go back to Control Center."),
            );
        }
        let start = self.panel_start(count);
        for (slot, i) in (start..count).take(ROWS).enumerate() {
            let rect @ Rect(x, y, w, _) = row(slot);
            tile(cr, self, rect, i == selected, 19.)?;
            let baseline = y + 50.;
            match panel {
                Panel::Audio(kind) => audio_row(cr, rect, kind, &self.services.devices(kind)[i])?,
                Panel::Notifications if i == 0 => {
                    short_label(cr, "Do Not Disturb", (x + 29., baseline), 695., 28., 590);
                    label(
                        cr,
                        if self.do_not_disturb { "On" } else { "Off" },
                        (x + w - 117., baseline),
                        24.,
                        490,
                        DIM,
                        Align::Right,
                    );
                    toggle(cr, x + w - 92., y + 40., self.do_not_disturb)?;
                }
                Panel::Notifications => {
                    let notice = &self.notifications[i - 1];
                    let capture = notice.capture.is_some();
                    if capture {
                        self.icon(cr, CAPTURE_ICON, (x + 22., y + 18., 44., 44.))?;
                    } else {
                        cr.arc(x + 44., y + 40., 6., 0., TAU);
                        cr.set_source_rgba(0.79, 0.86, 1., 0.85);
                        cr.fill()?;
                    }
                    let message = self.notifications[i - 1].text.replace(['\n', '\r'], " ");
                    short_label(
                        cr,
                        &message,
                        (x + 82., baseline),
                        if capture { 713. } else { 868. },
                        26.,
                        510,
                    );
                    if capture {
                        label(
                            cr,
                            "Gallery  ›",
                            (x + w - 24., baseline),
                            24.,
                            500,
                            DIM,
                            Align::Right,
                        );
                    }
                }
                _ => {
                    let (icon, name) = match panel {
                        Panel::Accessories => (Control::Accessories, "Bluetooth Accessories"),
                        _ if i == 0 => (Control::Profile, "Steam Profile"),
                        _ => (Control::Power, "Log Out"),
                    };
                    self.icon(cr, icon.icon(), (x + 24., y + 17., 46., 46.))?;
                    short_label(cr, name, (x + 93., baseline), 788., 28., 560);
                    tab_label(cr, "›", (x + w - 42., y + 38.), 42., 410, DIM);
                }
            }
        }
        let summary;
        let (detail, hint) = match panel {
            Panel::Audio(kind) => {
                let d = &self.services.devices(kind)[selected];
                let detail = match (kind, d.default) {
                    (Audio::Input, true) => "Default microphone",
                    (Audio::Input, false) => "Microphone",
                    (Audio::Output, true) => "Default output device",
                    (Audio::Output, false) => "Output device",
                };
                (
                    detail,
                    if d.default {
                        "← →  Adjust volume      Options  Mute / unmute"
                    } else {
                        "← →  Adjust volume      Select  Set default      Options  Mute / unmute"
                    },
                )
            }
            Panel::Accessories => {
                summary = self.controller_summary();
                (
                    summary.as_str(),
                    "Select to find, pair or manage Bluetooth devices.",
                )
            }
            Panel::Profile if selected == 0 => ("Steam account", "Open your profile in Steam."),
            Panel::Profile => (
                "End session",
                "Choose a power option or return to Control Center.",
            ),
            Panel::Notifications if selected == 0 => (
                "Notification banners",
                if self.do_not_disturb {
                    "Banners and notification sounds are paused."
                } else {
                    "Enable Do Not Disturb to pause banners and notification sounds."
                },
            ),
            _ if self.notifications[selected - 1].capture.is_some() => {
                ("Capture", "Select  Open gallery      Options  Dismiss")
            }
            _ => ("Notification", "Options  Dismiss"),
        };
        footer(cr, h, detail, self.control_message.as_deref().unwrap_or(hint))
    }
}

impl Home {
    fn paint_power(&mut self, cr: &Context, selected: usize) -> Result<(), Error> {
        self.heading(
            cr,
            Control::Power.icon(),
            "Power",
            &format!("{}  /  4", selected + 1),
        )?;
        for (i, name) in POWER_ACTIONS.iter().enumerate() {
            let r @ Rect(x, y, w, h) = power_rect(i);
            tile(cr, self, r, selected == i, 25.)?;
            cr.save()?;
            cr.translate(x + w / 2., y + h / 2.);
            cr.set_line_width(6.);
            cr.set_line_cap(cairo::LineCap::Round);
            cr.set_line_join(cairo::LineJoin::Round);
            if i == 1 {
                cr.set_source_rgb(RED.0, RED.1, RED.2);
            } else {
                cr.set_source_rgb(1., 1., 1.);
            }
            match i {
                0 => {
                    cr.move_to(2., -35.);
                    cr.line_to(-32., -35.);
                    cr.line_to(-32., 35.);
                    cr.line_to(2., 35.);
                    cr.move_to(-8., 0.);
                    cr.line_to(38., 0.);
                    cr.move_to(21., -17.);
                    cr.line_to(38., 0.);
                    cr.line_to(21., 17.);
                }
                1 => {
                    cr.arc(0., 4., 33., -1., TAU - 2.14);
                    cr.move_to(0., -39.);
                    cr.line_to(0., 0.);
                }
                2 => {
                    cr.move_to(-4., -37.);
                    cr.curve_to(-49., -30., -46., 36., 0., 36.);
                    cr.curve_to(19., 36., 32., 24., 37., 7.);
                    cr.curve_to(6., 20., -19., -9., -4., -37.);
                    cr.close_path();
                }
                _ => {
                    cr.move_to(-27., -27.);
                    cr.line_to(27., 27.);
                    cr.move_to(-27., 27.);
                    cr.line_to(27., -27.);
                }
            }
            cr.stroke()?;
            cr.restore()?;
            tab_label(
                cr,
                name,
                (x + w / 2., y + h + 36.),
                27.,
                if selected == i { 650 } else { 450 },
                if selected == i { WHITE } else { DIM },
            );
        }
        footer(
            cr,
            POWER,
            ["End session", "Power off", "Sleep mode", "Keep session open"][selected],
            [
                "End this session and return to the sign-in screen.",
                "Turn off this computer. Save your work before shutting down.",
                "Put the computer to sleep and keep this session open.",
                "Return to Control Center.",
            ][selected],
        )
    }

    pub(super) fn paint_create(&mut self, cr: &Context) -> Result<(), Error> {
        let selected = self.control_row;
        let slot = CREATE_ORDER.iter().position(|&i| i == selected).unwrap_or(2);
        self.heading(cr, CAPTURE_ICON, "Create", &format!("{}  /  6", slot + 1))?;
        let names = [
            "Screenshot",
            if self.recording_manual { "Stop" } else { "Record" },
            "Replay",
            "Save clip",
            "Gallery",
            "Shortcuts",
        ];
        for (i, action) in CREATE_ORDER.into_iter().enumerate() {
            let rect @ Rect(x, y, w, h) = create_rect(i);
            let focused = action == selected;
            tile(cr, self, rect, focused, 21.)?;
            cr.save()?;
            crate::home::rounded(cr, x, y, w, h, 21.);
            cr.clip();
            cr.set_source_rgb(1., 1., 1.);
            if action == 4 {
                if let Some(art) = self
                    .hubs
                    .media
                    .first()
                    .and_then(|m| m.preview())
                    .and_then(|path| self.art(&path))
                {
                    crate::home::image(cr, &art, (x, y, w, h), true)?;
                } else {
                    crate::home::hubs::paint_gallery_icon(cr, x + w / 2., y + h / 2., 65.)?;
                }
            } else {
                cr.translate(x + w / 2., y + h / 2.);
                cr.scale(0.74, 0.74);
                self.capture_glyph(cr, action)?;
            }
            cr.restore()?;
            tab_label(
                cr,
                names[action],
                (x + w / 2., y + h + 35.),
                23.,
                if focused { 650 } else { 480 },
                if focused { WHITE } else { DIM },
            );
        }
        let (title, help) = match selected {
            0 => ("Take screenshot", "Save the current screen to Media Gallery."),
            1 if self.recording_manual => ("Stop recording", "Save the recording to Media Gallery."),
            1 => ("Start recording", "Capture video until you stop recording."),
            2 if self.recording_replay => {
                ("Disable replay buffer", "Stop keeping recent gameplay in memory.")
            }
            2 => (
                "Enable replay buffer",
                "Keep recent gameplay ready to save as a clip.",
            ),
            3 => ("Save recent gameplay", "Save a clip from the replay buffer."),
            4 => ("Media Gallery", "Browse screenshots and recordings."),
            _ => (
                "Share shortcuts",
                "Choose what happens when you tap or hold Share.",
            ),
        };
        footer(
            cr,
            CAPTURE,
            title,
            self.control_message.as_deref().unwrap_or(help),
        )
    }

    fn paint_capture_gallery(&mut self, cr: &Context) -> Result<(), Error> {
        let n = self.hubs.media.len();
        let i = self.control_row.min(n.saturating_sub(1));
        let counter = if n > 0 {
            format!("{}  /  {n}", i + 1)
        } else {
            String::new()
        };
        self.heading(cr, CAPTURE_ICON, "Media Gallery", &counter)?;
        let rect @ Rect(x, y, w, h) = Rect(7., 111., 982., GALLERY - 260.);
        tile(cr, self, rect, n > 0, 23.)?;
        if let Some(item) = self.hubs.media.get(i).cloned() {
            cr.save()?;
            crate::home::rounded(cr, x, y, w, h, 23.);
            cr.clip();
            if let Some(art) = item.preview().and_then(|path| self.art(&path)) {
                crate::home::image(cr, &art, (x, y, w, h), false)?;
            } else {
                cr.set_source_rgb(0.83, 0.85, 0.9);
                crate::home::hubs::paint_gallery_icon(cr, 498., y + h / 2., 86.)?;
            }
            for (cx, symbol, show) in [(53., "‹", i > 0), (943., "›", i + 1 < n)] {
                if show {
                    cr.arc(cx, y + h / 2., 28., 0., TAU);
                    cr.set_source_rgba(0., 0., 0., 0.66);
                    cr.fill()?;
                    tab_label(cr, symbol, (cx, y + h / 2. - 4.), 44., 500, WHITE);
                }
            }
            cr.restore()?;
            footer(
                cr,
                GALLERY,
                &self.media_label(&item),
                if item.video {
                    "← →  Browse      Select  Play      Back  Return"
                } else {
                    "← →  Browse      Back  Return"
                },
            )
        } else {
            tab_label(cr, "No captures yet", (498., y + h / 2.), 32., 550, WHITE);
            footer(
                cr,
                GALLERY,
                "Screenshots and recordings",
                "Use Create to save your first capture.",
            )
        }
    }
}

impl Home {
    pub(in crate::home) fn preview_sheet(&mut self, view: &str) {
        self.game = usize::from(!self.games.is_empty());
        self.dock = CONTROL;
        let control = match view {
            "control-sound" | "control-mic" | "control-empty" => {
                let input = view == "control-mic";
                let devices = if input {
                    &mut self.services.input
                } else {
                    &mut self.services.output
                };
                if view != "control-empty" {
                    let names = if input {
                        ["Headset Microphone", "Built-in Microphone"]
                    } else {
                        ["Wireless Headset", "Built-in Speakers"]
                    };
                    for (i, name) in names.into_iter().enumerate() {
                        devices.push(crate::home::services::Device {
                            id: i.to_string(),
                            name: name.into(),
                            volume: if i == 0 { 72 } else if input { 45 } else { 125 },
                            default: i == 0,
                            muted: input && i == 1,
                        });
                    }
                }
                if input {
                    Control::Microphone
                } else {
                    Control::Sound
                }
            }
            "control-power" => Control::Power,
            "control-profile" => Control::Profile,
            "control-notifications" => {
                self.record_notification("Wireless headset connected");
                self.record_notification("Download complete");
                self.record_capture("Screenshot saved", "preview.png".into());
                Control::Notifications
            }
            "control-gallery" => {
                self.open_panel(Panel::Gallery);
                return;
            }
            _ => Control::Accessories,
        };
        self.control = self.dock.iter().position(|&c| c == control).unwrap_or_default();
        self.activate_control();
        if view == "control-bluetooth" {
            self.preview_bluetooth_guide();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn click(home: &mut Home, layout: Layout, rect: Rect) -> HomeAction {
        let (x, y, s) = rail::frame(layout, home.sheet_height());
        let Rect(left, top, w, h) = rect;
        home.click_control(layout, x + s * (left + w / 2.), y + s * (top + h / 2.))
    }

    #[test]
    fn sound_and_mic_sliders_match_their_displayed_ranges() {
        let rect = row(0);
        let left = rect.0 + TRACK_X;
        for kind in [Audio::Input, Audio::Output] {
            for level in 0..=kind.limit() {
                let x = left + kind.fraction(level) * TRACK_WIDTH;
                assert_eq!(volume_at(kind, x, rect), Some(level));
            }
            assert_eq!(volume_at(kind, left - 8., rect), Some(0));
            assert_eq!(volume_at(kind, left + TRACK_WIDTH + 8., rect), Some(kind.limit()));
            assert_eq!(volume_at(kind, left + TRACK_WIDTH + 10., rect), None);
            assert_eq!(kind.fraction(u16::MAX), 1.);
        }
    }

    #[test]
    fn control_center_amplifies_only_output_and_accepts_full_range_clicks() {
        let layout = Layout { height: 1080. };
        let mut home = Home::new_before_catalog();
        home.toggle_control();
        home.preview_sheet("control-sound");
        let (send, recv) = std::sync::mpsc::channel();
        home.service_requests = Some(send);
        home.services.output[0].volume = 100;
        home.press_control(Keysym::Right);
        assert!(matches!(recv.try_recv(), Ok(Request::Volume(Audio::Output, _, VolumeChange::Up))));
        let Rect(x, y, _, h) = row(0);
        for (start, end) in [(0, 153), (153, 0)] {
            home.services.output[0].volume = start;
            let target = x + TRACK_X + Audio::Output.fraction(end) * TRACK_WIDTH;
            click(&mut home, layout, Rect(target - 1., y, 2., h));
            assert!(matches!(
                recv.try_recv(),
                Ok(Request::Volume(Audio::Output, _, VolumeChange::Set(n))) if n == end
            ));
        }
        home.press_control(Keysym::Right);
        assert!(recv.try_recv().is_err());
        home.press_control(Keysym::Escape);
        home.preview_sheet("control-mic");
        home.services.input[0].volume = 100;
        home.press_control(Keysym::Right);
        assert!(recv.try_recv().is_err());
    }

    #[test]
    fn panel_targets_track_the_rail_across_output_shapes() {
        for height in [810., 1200., 1620., 1800., 2160.] {
            let layout = Layout { height };
            let mut home = Home::new_before_catalog();
            home.toggle_control();
            home.preview_sheet("control-sound");
            let (send, recv) = std::sync::mpsc::channel();
            home.service_requests = Some(send);
            for right in [false, true] {
                click(&mut home, layout, stepper(right, row(0)));
                let Request::Volume(Audio::Output, id, step) = recv.try_recv().unwrap() else {
                    panic!("unexpected device change")
                };
                assert_eq!(id, "0");
                assert_eq!(step, if right { VolumeChange::Up } else { VolumeChange::Down });
            }
            let Rect(x, y, _, h) = row(0);
            let tick = x + TRACK_X + TRACK_WIDTH * Audio::Output.fraction(100);
            click(&mut home, layout, Rect(tick - 1., y, 2., h));
            assert!(matches!(
                recv.try_recv(),
                Ok(Request::Volume(Audio::Output, _, VolumeChange::Set(100)))
            ));
            click(&mut home, layout, Rect(x, row(1).1, 230., h));
            assert!(matches!(recv.try_recv(),Ok(Request::Select(Audio::Output,id)) if id=="1"));
            home.press_control(Keysym::Escape);
            home.preview_sheet("control-power");
            click(&mut home, layout, power_rect(3));
            assert!(home.control_power.is_none());
            home.open_create();
            assert!(matches!(
                click(&mut home, layout, create_rect(2)),
                HomeAction::Capture
            ));
            click(&mut home, layout, create_rect(0));
            assert_eq!(home.control_panel, Some(Panel::Gallery));
            home.press_control(Keysym::Escape);
            assert_eq!(home.control_panel, Some(Panel::Create));
        }
    }

    #[test]
    fn scrolling_notifications_and_dismissing_keep_the_correct_row() {
        let layout = Layout { height: 1620. };
        let mut home = Home::new_before_catalog();
        home.toggle_control();
        for i in 0..8 {
            home.record_notification(&format!("Notice {i}"));
        }
        home.open_panel(Panel::Notifications);
        for _ in 0..7 {
            home.press_control(Keysym::Down);
        }
        click(&mut home, layout, row(1));
        assert_eq!(home.control_row, 5);
        home.press_control(Keysym::Menu);
        assert!(home.notifications.iter().all(|n| n.text != "Notice 3"));
        assert_eq!(home.notifications.len(), 7);
    }
}
