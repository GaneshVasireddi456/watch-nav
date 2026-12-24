#![cfg_attr(any(target_os = "none", wp2_sim), no_main, cfg_attr(target_os = "none", no_std))]

//! Route Nav: turn-by-turn directions with the watch's own GPS. The phone sends the route once (`route.rs`).

#[cfg_attr(not(any(target_os = "none", wp2_sim)), allow(dead_code))]
mod cue;
#[allow(dead_code)]
mod font;
#[rustfmt::skip]
mod fonts;
#[cfg_attr(not(any(target_os = "none", wp2_sim)), allow(dead_code))]
mod route;
#[cfg_attr(not(any(target_os = "none", wp2_sim)), allow(dead_code))]
mod state;
#[allow(dead_code)]
mod sign;
#[cfg_attr(not(any(target_os = "none", wp2_sim)), allow(dead_code))]
mod view;

#[cfg(not(any(target_os = "none", wp2_sim)))]
fn main() {}

#[cfg(any(target_os = "none", wp2_sim))]
mod device {
    use crate::cue::{Cue, Cues};
    use crate::route::{Got, MAX, Receiver, Route, Tracker};
    use crate::state::State;
    use crate::view::{self, Screen, Tap};
    use cmf_wp2_app::{Api, BUTTON, GPS, MSG_MAX, PAUSE, RESUME, TOUCH_DOWN};
    use cmf_wp2_ui::haptic::{self, Motor, Pattern};

    cmf_wp2_app::entry!(main);
    cmf_wp2_app::app_icon!();

    /// "Route Nav is open": it tells the phone's page which app to talk to.
    const HELLO: &[u8] = b"r1Q";
    const SAVED: &[u8] = b"r1K";
    const FAILED: &[u8] = b"r1F";
    const HELLO_MS: u32 = 3_000;
    /// No fix for this long: the screen says the GPS is weak.
    const WEAK_MS: u32 = 8_000;
    const CONFIRM_MS: u32 = 8_000;
    /// A transfer that stopped.
    const QUIET_MS: u32 = 10_000;
    const TURN_NOW: Pattern = Pattern::new(&[(1000, 120), (0, 90), (1000, 120), (0, 90), (1000, 120), (0, 0)]);

    // too big for the 8 KiB stack
    static mut KEPT: [u8; MAX] = [0; MAX];
    static mut RX: Receiver = Receiver::new();
    static mut TRACK: Tracker = Tracker::new();

    fn main(api: &'static Api) -> i32 {
        // SAFETY: one thread, and these are the only references.
        let (kept, rx, track) = unsafe {
            (&mut *core::ptr::addr_of_mut!(KEPT), &mut *core::ptr::addr_of_mut!(RX), &mut *core::ptr::addr_of_mut!(TRACK))
        };
        let mut motor = Motor::new(api);
        let mut cues = Cues::default();
        // the route kept from last time goes on
        let mut len = api.load(kept).max(0) as usize;
        if let Some(r) = Route::parse(&kept[..len.min(MAX)]) {
            track.start(&r);
        } else {
            len = 0;
        }
        let mut gps = false;
        let mut no_gps = false;
        let (mut sats, mut fixed): (u8, Option<u32>) = (0, None);
        let mut receiving: Option<(u8, u32)> = None;
        let mut confirm: Option<u32> = None;
        let mut hello: Option<u32> = None;
        let mut st = State::new();
        let mut shown: Option<(State, Screen)> = None;
        let mut lit = false;
        loop {
            motor.update();
            let now = api.now();
            let since = |t: u32| now.wrapping_sub(t);
            if receiving.is_some_and(|(_, t)| since(t) > QUIET_MS) {
                receiving = None;
            }
            let on = len > 0 && !track.arrived();
            if on != gps && !no_gps {
                gps = on;
                no_gps = api.gps(on) != 0 && on;
            }
            if !on || confirm.is_some_and(|t| since(t) > CONFIRM_MS) {
                confirm = None;
            }
            if hello.is_none_or(|t| since(t) > HELLO_MS) {
                api.send(HELLO); // fails while no phone listens
                hello = Some(now);
            }
            let awake = on || receiving.is_some();
            if awake != lit {
                lit = awake;
                api.keep_screen_on(lit);
            }
            if let Some(r) = Route::parse(&kept[..len]) {
                let weak = fixed.is_none_or(|t| since(t) > WEAK_MS);
                st = track.state(&r, api.time().map(|t| (t.hour, t.minute)), weak && !track.arrived());
                if fixed.is_none() {
                    st = State::new();
                    st.set_road(r.destination());
                }
            }
            let screen = match (receiving, confirm) {
                (Some((p, _)), _) => Screen::Receiving(p / 5 * 5), // a redraw every 5 %
                _ if len == 0 => Screen::Empty,
                _ if no_gps => Screen::NoGps,
                (_, Some(_)) => Screen::Confirm,
                _ if fixed.is_none() => Screen::Finding(sats),
                _ => Screen::Guide,
            };
            if shown.is_none_or(|(s, k)| k != screen || (screen == Screen::Guide && s != st)) {
                let mut surface = api;
                view::draw(&mut surface, &st, screen);
                api.show();
                shown = Some((st, screen));
            }
            if screen == Screen::Guide || screen == Screen::Confirm {
                match cues.next(&st) {
                    Cue::Soon => motor.play(haptic::DOUBLE),
                    Cue::Now => motor.play(TURN_NOW),
                    Cue::Off | Cue::Arrived => motor.play(haptic::DONE),
                    Cue::None => {}
                }
            }
            match api.event(motor.wait().unwrap_or(1000).min(1000)) {
                Some(e) if e.kind == BUTTON => {
                    if track.arrived() && len > 0 {
                        api.save(&[]); // done with it
                    }
                    api.gps(false);
                    return 0;
                }
                Some(e) if e.kind == GPS => {
                    sats = e.y.clamp(0, 99) as u8;
                    if let (Some(f), Some(r)) = (api.gps_fix().filter(|f| f.fix > 0), Route::parse(&kept[..len])) {
                        track.fix(&r, f.lat_e7, f.lon_e7);
                        fixed = Some(api.now());
                    }
                }
                Some(e) if e.kind == TOUCH_DOWN && on && receiving.is_none() => match confirm {
                    None => {
                        motor.play(haptic::TICK);
                        confirm = Some(api.now());
                    }
                    Some(_) => match view::tapped(e.y as i32) {
                        Some(Tap::Stop) => {
                            motor.play(haptic::TICK);
                            api.save(&[]);
                            (len, confirm, fixed, cues) = (0, None, None, Cues::default());
                        }
                        Some(Tap::Keep) => {
                            motor.play(haptic::TICK);
                            confirm = None;
                        }
                        None => {}
                    },
                },
                Some(e) if e.kind == PAUSE => {
                    motor.off();
                    loop {
                        match api.event(u32::MAX).map(|e| e.kind) {
                            Some(RESUME) => break,
                            Some(BUTTON) => return 0,
                            _ => {}
                        }
                    }
                    // the loader turns the GPS off and on again around a popup
                    (lit, shown, hello) = (false, None, None);
                }
                _ => {}
            }
            let mut buf = [0u8; MSG_MAX];
            while let Some(m) = api.recv(&mut buf) {
                match rx.take(m) {
                    Got::Nothing => {}
                    Got::Part(p) => receiving = Some((p, api.now())),
                    Got::Broken => {
                        receiving = None;
                        api.send(FAILED);
                    }
                    Got::Whole(n) => {
                        receiving = None;
                        if api.save(&rx.buf[..n]) != 0 {
                            api.send(FAILED);
                            continue;
                        }
                        kept[..n].copy_from_slice(&rx.buf[..n]);
                        len = n;
                        if let Some(r) = Route::parse(&kept[..n]) {
                            track.start(&r);
                        }
                        (fixed, confirm, cues) = (None, None, Cues::default());
                        api.send(SAVED);
                        motor.play(haptic::DONE);
                    }
                }
            }
        }
    }
}
