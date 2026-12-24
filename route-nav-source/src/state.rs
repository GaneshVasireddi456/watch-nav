//! What the guide screen shows.

pub const ROAD_MAX: usize = 60;
pub const F_ACTIVE: u8 = 1;
pub const F_ARRIVED: u8 = 2;
pub const F_OFF: u8 = 4;
pub const F_WEAK: u8 = 8;
pub const F_WALKING: u8 = 16;

pub mod man {
    pub const NONE: u8 = 0;
    pub const CONTINUE: u8 = 1;
    pub const SLIGHT_LEFT: u8 = 2;
    pub const LEFT: u8 = 3;
    pub const SHARP_LEFT: u8 = 4;
    pub const SLIGHT_RIGHT: u8 = 5;
    pub const RIGHT: u8 = 6;
    pub const SHARP_RIGHT: u8 = 7;
    pub const KEEP_LEFT: u8 = 8;
    pub const KEEP_RIGHT: u8 = 9;
    pub const UTURN: u8 = 10;
    pub const ROUNDABOUT: u8 = 11;
    pub const ARRIVE: u8 = 13;
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct State {
    pub flags: u8,
    pub maneuver: u8,
    pub exit: u8,
    pub after: u8,
    pub dist_m: u32,
    pub left_m: u32,
    pub left_min: u16,
    pub eta: u16,
    pub done: u16,
    pub road: [u8; ROAD_MAX],
    pub road_len: u8,
}

impl State {
    pub const fn new() -> State {
        State {
            flags: 0,
            maneuver: 0,
            exit: 0,
            after: 0,
            dist_m: 0,
            left_m: 0,
            left_min: 0,
            eta: 0,
            done: 0,
            road: [0; ROAD_MAX],
            road_len: 0,
        }
    }

    pub fn set_road(&mut self, name: &[u8]) {
        let t = cmf_wp2_ui::text::fit(name, ROAD_MAX);
        self.road[..t.len()].copy_from_slice(t.as_bytes());
        self.road_len = t.len() as u8;
    }

    pub fn road(&self) -> &str {
        core::str::from_utf8(&self.road[..self.road_len as usize]).unwrap_or("")
    }
    pub fn is(&self, flag: u8) -> bool {
        self.flags & flag != 0
    }
}
