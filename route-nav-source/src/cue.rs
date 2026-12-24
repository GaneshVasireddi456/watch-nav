//! When to buzz. Pure. Two per turn: "coming up", then "now". One on arrival, one on leaving the route.

use crate::state::{F_ACTIVE, F_ARRIVED, F_OFF, F_WALKING, State, man};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cue {
    None,
    Soon,
    Now,
    Off,
    Arrived,
}

/// The distance going up by more than this is the next turn, even with the same sign.
const NEXT_M: u32 = 40;

#[derive(Default)]
pub struct Cues {
    maneuver: u8,
    dist_m: u32,
    soon: bool,
    now: bool,
    off: bool,
    arrived: bool,
}

impl Cues {
    pub fn next(&mut self, s: &State) -> Cue {
        if !s.is(F_ACTIVE) {
            *self = Cues::default();
            return Cue::None;
        }
        if s.is(F_ARRIVED) {
            let first = !self.arrived;
            self.arrived = true;
            return if first { Cue::Arrived } else { Cue::None };
        }
        if s.is(F_OFF) {
            let first = !self.off;
            *self = Cues { off: true, ..Cues::default() };
            return if first { Cue::Off } else { Cue::None };
        }
        (self.off, self.arrived) = (false, false);
        if s.maneuver != self.maneuver || s.dist_m > self.dist_m.saturating_add(NEXT_M) {
            (self.soon, self.now) = (false, false);
        }
        (self.maneuver, self.dist_m) = (s.maneuver, s.dist_m);
        // arriving has its own buzz, going straight on needs none
        if matches!(s.maneuver, man::NONE | man::CONTINUE | man::ARRIVE) {
            return Cue::None;
        }
        let (soon, now) = if s.is(F_WALKING) { (50, 15) } else { (250, 40) };
        if s.dist_m <= now && !self.now {
            (self.soon, self.now) = (true, true);
            return Cue::Now;
        }
        if s.dist_m <= soon && !self.soon {
            self.soon = true;
            return Cue::Soon;
        }
        Cue::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(steps: &[(u8, u8, u32)]) -> Vec<Cue> {
        let mut c = Cues::default();
        steps
            .iter()
            .map(|&(flags, maneuver, dist_m)| c.next(&State { flags: flags | F_ACTIVE, maneuver, dist_m, ..State::new() }))
            .filter(|c| *c != Cue::None)
            .collect()
    }

    #[test]
    fn each_turn_buzzes_twice() {
        let r = man::RIGHT;
        assert_eq!(
            run(&[(0, r, 900), (0, r, 240), (0, r, 120), (0, r, 38), (0, r, 5), (0, r, 600), (0, r, 200), (0, r, 9)]),
            [Cue::Soon, Cue::Now, Cue::Soon, Cue::Now]
        );
    }

    #[test]
    fn walking_buzzes_later() {
        assert_eq!(run(&[(F_WALKING, man::LEFT, 200), (F_WALKING, man::LEFT, 45), (F_WALKING, man::LEFT, 12)]), [Cue::Soon, Cue::Now]);
    }

    #[test]
    fn jitter_straight_on_and_repeats_are_quiet() {
        assert_eq!(run(&[(0, man::LEFT, 30), (0, man::LEFT, 55), (0, man::LEFT, 20), (0, man::CONTINUE, 10)]), [Cue::Now]);
        assert_eq!(run(&[(F_OFF, 0, 0), (F_OFF, 0, 0), (F_ARRIVED, man::ARRIVE, 0), (F_ARRIVED, man::ARRIVE, 0)]),
            [Cue::Off, Cue::Arrived]);
    }
}
