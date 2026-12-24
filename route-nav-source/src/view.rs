//! The screens, drawn against `Surface`: the watch through `&Api`, a framebuffer in the simulator and tests.
//! `icon` is adapted from Vela Nav (MIT, arunk140), as are `font.rs`, `fonts.rs` and `sign.rs`.

use crate::font::Font;
use crate::fonts::{L, S, XL};
use crate::state::{F_ARRIVED, F_OFF, F_WEAK, State, man};
use crate::sign::{Sign, head};
use cmf_wp2_ui::draw::{arc, disc, ring, rrect};
use cmf_wp2_ui::motion::{cos, sin};
use cmf_wp2_ui::{C, Rgb, SIZE, Surface, geom};
use core::fmt::Write;

const BLACK: Rgb = Rgb(0, 0, 0);
const WHITE: Rgb = Rgb(255, 255, 255);
const GREY: Rgb = Rgb(150, 150, 156);
const TRACK: Rgb = Rgb(44, 44, 48);
const GREEN: Rgb = Rgb(46, 211, 160);
const AMBER: Rgb = Rgb(255, 170, 0);
const RED: Rgb = Rgb(228, 48, 48);

/// What the watch shows, besides the state itself.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Screen {
    /// No route kept.
    Empty,
    /// A route is arriving: percent.
    Receiving(u8),
    /// Satellites in use, before the first fix.
    Finding(u8),
    NoGps,
    Guide,
    /// "Stop route", after a tap.
    Confirm,
}

pub struct Buf {
    b: [u8; 32],
    n: usize,
}

impl Buf {
    pub fn new() -> Buf {
        Buf { b: [0; 32], n: 0 }
    }
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.b[..self.n]).unwrap_or("")
    }
}

impl Write for Buf {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let end = self.n + s.len();
        self.b.get_mut(self.n..end).ok_or(core::fmt::Error)?.copy_from_slice(s.as_bytes());
        self.n = end;
        Ok(())
    }
}

/// A distance as a person says it: steps of 10 m, then tenths of a km, then whole km.
pub fn distance(m: u32) -> (Buf, &'static str) {
    let mut b = Buf::new();
    let unit = if m < 995 {
        let _ = write!(b, "{}", if m < 10 { m } else { (m + 5) / 10 * 10 });
        "m"
    } else if m < 9_950 {
        let t = (m + 50) / 100;
        let _ = write!(b, "{}.{}", t / 10, t % 10);
        "km"
    } else {
        let _ = write!(b, "{}", (m.min(99_999_000) + 500) / 1000);
        "km"
    };
    (b, unit)
}

pub fn duration(min: u16) -> Buf {
    let mut b = Buf::new();
    let _ = if min < 60 { write!(b, "{min} min") } else { write!(b, "{} h {:02}", min / 60, min % 60) };
    b
}

fn dir(a: u16, r: i32) -> (i32, i32) {
    ((r * sin(a)) >> 14, -(r * cos(a)) >> 14)
}

/// A turn sign in a box of radius `r` around (cx, cy).
pub fn icon(s: &mut impl Surface, code: u8, cx: i32, cy: i32, r: i32, c: Rgb) {
    let w = (r * 2 / 7).max(4);
    let mut g = Sign::new(w);
    let hl = r * 3 / 5;
    let turn = |g: &mut Sign, a: u16, elbow: i32, len: i32, lean: i32, hl: i32| {
        let sh = dir(a, len - hl / 2);
        let x = cx - lean;
        let e = (x, cy + elbow);
        let tip = (x + dir(a, len).0, e.1 + dir(a, len).1);
        g.seg((x, cy + r), e).seg(e, (x + sh.0, e.1 + sh.1)).tri(head(tip, a, hl));
    };
    let gentle = |g: &mut Sign, a: u16, elbow: i32| turn(g, a, elbow, r, dir(a, r * 2 / 5).0 / 2, hl);
    let sharp = |g: &mut Sign, a: u16| turn(g, a, -r * 3 / 4, r * 13 / 10, dir(a, r).0 * 7 / 10, r / 2);
    let square = |g: &mut Sign, sign: i32| {
        let rho = r * 3 / 5;
        let (x, y) = (cx - sign * r / 2, cy - r / 3);
        let tip = (cx + sign * r, y);
        let start = if sign > 0 { 0x8000 } else { 0 };
        g.seg((x, cy + r), (x, y + rho))
            .arc((x + sign * rho, y + rho), rho, start, sign * 0x4000, 6)
            .seg((x + sign * rho, y), (tip.0 - sign * hl / 2, y))
            .tri(head(tip, if sign > 0 { 0x4000 } else { 0xC000 }, hl));
    };
    match code {
        man::SLIGHT_LEFT => gentle(&mut g, 0xE000, 0),
        man::SLIGHT_RIGHT => gentle(&mut g, 0x2000, 0),
        man::LEFT => square(&mut g, -1),
        man::RIGHT => square(&mut g, 1),
        man::SHARP_LEFT => sharp(&mut g, 0xA000),
        man::SHARP_RIGHT => sharp(&mut g, 0x6000),
        man::KEEP_LEFT => gentle(&mut g, 0xF000, r / 4),
        man::KEEP_RIGHT => gentle(&mut g, 0x1000, r / 4),
        man::UTURN => {
            // India drives on the left: the U opens to the right
            let (rx, top) = (r / 2, cy - r / 4);
            g.seg((cx - rx, cy + r), (cx - rx, top))
                .arc((cx, top), rx, 0x8000, 0x8000, 10)
                .seg((cx + rx, top), (cx + rx, cy + r - hl / 2))
                .tri(head((cx + rx, cy + r), 0x8000, hl));
        }
        man::ROUNDABOUT => {
            let rr = r / 2;
            g.ring((cx, cy), rr)
                .seg((cx, cy + r), (cx, cy + rr))
                .seg((cx, cy - rr), (cx, cy - r - 4 + r / 4))
                .tri(head((cx, cy - r - 4), 0, r / 2));
        }
        man::ARRIVE => {
            let pin = cy - r / 4;
            let (hole, edge) = (r / 5, r / 2);
            let mut g = Sign::new(edge - hole);
            g.ring((cx, pin), (edge + hole) / 2).tri([(cx - edge + 2, pin + r / 5), (cx + edge - 2, pin + r / 5), (cx, cy + r)]);
            g.draw(s, cx - r, cy - r, cx + r, cy + r + 4, c.rgb565(), 0);
            disc(s, cx, pin, hole, BLACK, c);
            return;
        }
        // straight on, and any sign a newer phone app may send
        _ => {
            g.seg((cx, cy + r), (cx, cy - r + hl / 2)).tri(head((cx, cy - r), 0, hl));
        }
    }
    let m = w + 6;
    g.draw(s, cx - r - m, cy - r - m, cx + r + m, cy + r + m, c.rgb565(), 0);
}

/// Small text centred at baseline `y`, cut to what the round edge leaves. Letters the font lacks are left out: the
/// phone sends road names in Latin letters.
fn small(s: &mut impl Surface, y: i32, t: &str, c: Rgb) {
    let (x0, x1) = geom::chord(y - S.cap, y + S.descent / 2, 22);
    S.centre(s, C, y, t, x1 - x0, c.rgb565(), 0);
}

fn title(s: &mut impl Surface, f: &Font, y: i32, t: &str, c: Rgb) {
    f.draw(s, C - f.width(t) / 2, y, t, c.rgb565(), 0);
}

fn message(s: &mut impl Surface, head: &str, c: Rgb, a: &str, b: &str) {
    title(s, &L, 216, head, c);
    small(s, 262, a, GREY);
    small(s, 292, b, GREY);
}

/// Half the progress ring's gap at 12 o'clock, in 1/65536 turns.
const GAP: u32 = 2600;

/// The two buttons of the "Stop route?" screen: top edge, height.
const STOP_Y: (i32, i32) = (196, 74);
const KEEP_Y: (i32, i32) = (288, 74);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tap {
    Stop,
    Keep,
}

pub fn tapped(y: i32) -> Option<Tap> {
    let on = |b: (i32, i32)| (b.0..b.0 + b.1).contains(&y);
    if on(STOP_Y) {
        Some(Tap::Stop)
    } else if on(KEEP_Y) {
        Some(Tap::Keep)
    } else {
        None
    }
}

fn button(s: &mut impl Surface, at: (i32, i32), t: &str, c: Rgb) {
    rrect(s, C - 125, at.0, 250, at.1, at.1 / 2, c, BLACK);
    L.draw(s, C - L.width(t) / 2, at.0 + (at.1 + L.cap) / 2, t, WHITE.rgb565(), c.rgb565());
}

fn guide(s: &mut impl Surface, st: &State) {
    // open at the top, where the watch draws its clock
    let (from, span) = (0xC000 + GAP, 65536 - 2 * GAP);
    arc(s, C, C, 221, 229, from as u16, span, TRACK, None, BLACK);
    let fill = span * st.done as u32 / 1000;
    if fill > 0 {
        arc(s, C, C, 221, 229, from as u16, fill, GREEN, None, BLACK);
    }
    if st.is(F_OFF) {
        let (num, unit) = distance(st.dist_m);
        title(s, &L, 150, "Off route", AMBER);
        let w = XL.width(num.as_str()) + 10 + L.width(unit);
        let end = XL.draw(s, C - w / 2, 244, num.as_str(), WHITE.rgb565(), 0);
        L.draw(s, end + 10, 244, unit, GREY.rgb565(), 0);
        small(s, 296, "Route is to the", GREY);
        small(s, 328, st.road(), WHITE);
        return;
    }
    icon(s, st.maneuver, C, 112, 50, GREEN);
    if st.maneuver == man::ROUNDABOUT && (1..=9).contains(&st.exit) {
        let mut b = Buf::new();
        let _ = write!(b, "{}", st.exit);
        S.draw(s, C - S.width(b.as_str()) / 2, 112 + S.cap / 2, b.as_str(), WHITE.rgb565(), 0);
    }
    if st.after != man::NONE {
        S.draw(s, 336, 96, "then", GREY.rgb565(), 0);
        icon(s, st.after, 362, 124, 16, GREY);
    }
    let (num, unit) = distance(st.dist_m);
    let w = XL.width(num.as_str()) + 10 + L.width(unit);
    let end = XL.draw(s, C - w / 2, 256, num.as_str(), WHITE.rgb565(), 0);
    L.draw(s, end + 10, 256, unit, GREY.rgb565(), 0);
    small(s, 302, st.road(), WHITE);
    title(s, &L, 358, duration(st.left_min).as_str(), GREEN);
    let (left, unit) = distance(st.left_m);
    let mut b = Buf::new();
    let _ = write!(b, "{} {unit} · {:02}:{:02}", left.as_str(), st.eta / 60, st.eta % 60);
    small(s, 394, b.as_str(), GREY);
    if st.is(F_WEAK) {
        small(s, 424, "Weak GPS", AMBER);
    }
}

pub fn draw(s: &mut impl Surface, st: &State, screen: Screen) {
    s.rect(0, 0, SIZE, SIZE, 0);
    match screen {
        Screen::Empty => {
            ring(s, C, 118, 40, 46, GREEN, BLACK);
            icon(s, man::RIGHT, C, 118, 20, GREEN);
            message(s, "No route", WHITE, "Send one from Watch Nav", "on your iPhone");
        }
        Screen::Receiving(p) => {
            arc(s, C, C, 221, 229, (0xC000 + GAP) as u16, 65536 - 2 * GAP, TRACK, None, BLACK);
            arc(s, C, C, 221, 229, (0xC000 + GAP) as u16, (65536 - 2 * GAP) * p.min(100) as u32 / 100, GREEN, None, BLACK);
            message(s, "Saving route", WHITE, "Keep the phone close", "");
        }
        Screen::Finding(n) => {
            let mut b = Buf::new();
            let _ = write!(b, "{n} satellites");
            message(s, "Waiting…", WHITE, "Finding GPS, stay outdoors", b.as_str());
            small(s, 150, st.road(), GREEN);
        }
        Screen::NoGps => message(s, "No GPS", AMBER, "Update the App Loader", "in FMC Companion"),
        Screen::Confirm => {
            title(s, &L, 150, "Stop route", WHITE);
            button(s, STOP_Y, "Stop", RED);
            button(s, KEEP_Y, "Resume", TRACK);
        }
        Screen::Guide if st.is(F_ARRIVED) => {
            icon(s, man::ARRIVE, C, 140, 54, GREEN);
            title(s, &L, 260, "Arrived", WHITE);
            small(s, 304, st.road(), GREY);
        }
        Screen::Guide => guide(s, st),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distances_and_times_read_well() {
        let d = |m| {
            let (b, u) = distance(m);
            format!("{} {u}", b.as_str())
        };
        assert_eq!([0, 7, 14, 349, 994, 995, 1249, 9949, 9950, 123_456].map(d),
            ["0 m", "7 m", "10 m", "350 m", "990 m", "1.0 km", "1.2 km", "9.9 km", "10 km", "123 km"]);
        assert_eq!(d(u32::MAX), "99999 km");
        assert_eq!([0, 59, 60, 125].map(|m| duration(m).as_str().to_string()), ["0 min", "59 min", "1 h 00", "2 h 05"]);
    }

    #[test]
    fn the_fonts_have_every_word_shown() {
        for t in ["Waiting…", "No route", "Saving route", "Stop route", "Stop", "Resume", "Ready", "Arrived", "Off route", "0123456789 min h km"] {
            assert!(L.covers(t), "{t}");
        }
    }

    #[test]
    fn taps_hit_the_buttons() {
        assert_eq!([100, 230, 320, 440].map(tapped), [None, Some(Tap::Stop), Some(Tap::Keep), None]);
    }
}
