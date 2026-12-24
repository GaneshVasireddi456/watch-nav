//! The route the phone packed (`packRoute` in Watch Nav's page) and where on it the watch is. Pure, integers only:
//! the watch has no FPU. Lengths are decimetres.
//!
//! Little-endian, at most 4096 bytes, kept as it came:
//!
//! | Offset | Field |
//! |---|---|
//! | 0 | `R1` |
//! | 2 | u8 0 drive, 1 cycle, 2 walk |
//! | 3 | u8 metres the line may be off the road (it was thinned to fit) |
//! | 4, 8 | i32 latitude, longitude of the origin, 1e-7° |
//! | 12 | u16 cos(latitude), Q15 |
//! | 14 | u16 decimetres a unit |
//! | 16 | u32 seconds the route takes |
//! | 20 | u16 points, u8 turns, u8 0 |
//! | 24 | points: i16 east, i16 north, in units from the origin |
//! | then | turns, 8 bytes: u16 point, u8 sign, u8 exit, u16 name offset, u8 name length, u8 0; the last is the arrival |
//! | then | names, UTF-8 |

use crate::state::{F_ACTIVE, F_ARRIVED, F_OFF, F_WALKING, F_WEAK, State, man};

pub const MAX: usize = 4096;
pub const POINTS: usize = 700;
const HEAD: usize = 24;

#[derive(Clone, Copy)]
pub struct Route<'a> {
    b: &'a [u8],
    n: usize,
    turns: usize,
}

impl<'a> Route<'a> {
    /// None for anything that is not a whole, consistent route: any phone in range can write to the app.
    pub fn parse(b: &'a [u8]) -> Option<Route<'a>> {
        if b.len() < HEAD || b.len() > MAX || !b.starts_with(b"R1") {
            return None;
        }
        let r = Route { b, n: u16::from_le_bytes([b[20], b[21]]) as usize, turns: b[22] as usize };
        let names = HEAD + 4 * r.n + 8 * r.turns;
        if !(2..=POINTS).contains(&r.n) || r.turns == 0 || b.len() < names || r.u16(14) == 0 {
            return None;
        }
        let mut last = 0;
        for i in 0..r.turns {
            let t = r.turn(i);
            if t.point < last || t.point >= r.n || names + t.name.0 + t.name.1 > b.len() {
                return None;
            }
            last = t.point;
        }
        (last == r.n - 1).then_some(r)
    }
    fn u16(&self, i: usize) -> u16 {
        u16::from_le_bytes([self.b[i], self.b[i + 1]])
    }
    fn i32(&self, i: usize) -> i32 {
        i32::from_le_bytes([self.b[i], self.b[i + 1], self.b[i + 2], self.b[i + 3]])
    }
    fn point(&self, i: usize) -> [i64; 2] {
        let k = self.u16(14) as i64;
        [self.u16(HEAD + 4 * i) as i16 as i64 * k, self.u16(HEAD + 4 * i + 2) as i16 as i64 * k]
    }
    fn turn(&self, i: usize) -> Turn {
        let at = HEAD + 4 * self.n + 8 * i;
        Turn {
            point: self.u16(at) as usize,
            sign: self.b[at + 2],
            exit: self.b[at + 3],
            name: (self.u16(at + 4) as usize, self.b[at + 6] as usize),
        }
    }
    fn name(&self, t: &Turn) -> &'a [u8] {
        let at = HEAD + 4 * self.n + 8 * self.turns + t.name.0;
        &self.b[at..at + t.name.1]
    }
    /// The place it goes to.
    pub fn destination(&self) -> &'a [u8] {
        self.name(&self.turn(self.turns - 1))
    }
    fn walking(&self) -> bool {
        self.b[2] == 2
    }
    /// A position as decimetres east and north of the origin; 1e-7° of latitude is 0.111195 dm.
    fn local(&self, lat_e7: i32, lon_e7: i32) -> [i64; 2] {
        let (dy, dx) = (lat_e7 as i64 - self.i32(4) as i64, lon_e7 as i64 - self.i32(8) as i64);
        [dx * 111_195 / 1_000_000 * self.u16(12) as i64 / 32768, dy * 111_195 / 1_000_000]
    }
}

struct Turn {
    point: usize,
    sign: u8,
    exit: u8,
    name: (usize, usize),
}

struct Hit {
    /// Decimetres off the line, and along it.
    off: i64,
    along: i64,
    at: [i64; 2],
}

pub struct Tracker {
    /// Decimetres from the start to each point.
    cum: [u32; POINTS],
    n: usize,
    along: i64,
    pos: [i64; 2],
    strays: u8,
    arrived: bool,
}

impl Tracker {
    pub const fn new() -> Tracker {
        Tracker { cum: [0; POINTS], n: 0, along: 0, pos: [0; 2], strays: 0, arrived: false }
    }

    pub fn start(&mut self, r: &Route) {
        (self.n, self.along, self.pos, self.strays, self.arrived) = (r.n, 0, r.point(0), 0, false);
        self.cum[0] = 0;
        for i in 1..r.n {
            let (a, b) = (r.point(i - 1), r.point(i));
            self.cum[i] = self.cum[i - 1].saturating_add(isqrt(sq(b[0] - a[0]) + sq(b[1] - a[1])) as u32);
        }
    }

    fn len(&self) -> i64 {
        self.cum[self.n - 1] as i64
    }

    fn nearest(&self, r: &Route, p: [i64; 2], from: i64, to: i64) -> Option<Hit> {
        let mut best: Option<Hit> = None;
        for i in 1..self.n {
            let (s0, s1) = (self.cum[i - 1] as i64, self.cum[i] as i64);
            if s1 < from || s0 > to {
                continue;
            }
            let (a, b) = (r.point(i - 1), r.point(i));
            let d = [b[0] - a[0], b[1] - a[1]];
            let len2 = sq(d[0]) + sq(d[1]);
            let dot = (p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1];
            // share of the segment, Q12
            let f = if len2 == 0 { 0 } else { (dot.clamp(0, len2) as i128 * 4096 / len2 as i128) as i64 };
            let q = [a[0] + d[0] * f / 4096, a[1] + d[1] * f / 4096];
            let off = isqrt(sq(p[0] - q[0]) + sq(p[1] - q[1]));
            if best.as_ref().is_none_or(|b| off < b.off) {
                best = Some(Hit { off, along: s0 + (s1 - s0) * f / 4096, at: q });
            }
        }
        best
    }

    /// A GPS fix, about once a second.
    pub fn fix(&mut self, r: &Route, lat_e7: i32, lon_e7: i32) {
        if self.arrived {
            return;
        }
        self.pos = r.local(lat_e7, lon_e7);
        let allow = (if r.walking() { 350 } else { 450 }) + r.b[3] as i64 * 10;
        // near where it was first: a route that passes itself does not jump
        let mut hit = self.nearest(r, self.pos, self.along - 500, self.along + 4000);
        if hit.as_ref().is_none_or(|h| h.off > allow) {
            hit = self.nearest(r, self.pos, 0, i64::MAX);
        }
        let Some(h) = hit.filter(|h| h.off <= allow) else {
            self.strays = self.strays.saturating_add(1);
            return;
        };
        self.strays = 0;
        // jitter pulls back a little; the distance shown does not go up for it
        if h.along > self.along || self.along - h.along > 300 {
            self.along = h.along;
        }
        if self.len() - self.along < 250 {
            (self.arrived, self.along) = (true, self.len());
        }
    }

    pub fn arrived(&self) -> bool {
        self.arrived
    }

    pub fn state(&self, r: &Route, clock: Option<(u8, u8)>, weak: bool) -> State {
        let mut s = State::new();
        s.flags = F_ACTIVE | if r.walking() { F_WALKING } else { 0 } | if weak { F_WEAK } else { 0 };
        let (len, left) = (self.len().max(1), self.len() - self.along);
        s.left_m = (left / 10) as u32;
        s.done = (self.along * 1000 / len) as u16;
        let secs = r.i32(16) as u32 as i64 * left / len;
        s.left_min = (secs + 59).div_euclid(60).min(u16::MAX as i64) as u16;
        if let Some((h, m)) = clock {
            s.eta = ((h as i64 * 60 + m as i64 + s.left_min as i64) % 1440) as u16;
        }
        if self.arrived {
            s.flags |= F_ARRIVED;
            s.maneuver = man::ARRIVE;
            s.set_road(r.destination());
            return s;
        }
        if self.strays >= 4 {
            s.flags |= F_OFF;
            if let Some(h) = self.nearest(r, self.pos, 0, i64::MAX) {
                s.dist_m = (h.off / 10) as u32;
                s.set_road(compass(h.at[0] - self.pos[0], h.at[1] - self.pos[1]).as_bytes());
            }
            return s;
        }
        let i = (0..r.turns).find(|&i| self.cum[r.turn(i).point] as i64 > self.along + 10).unwrap_or(r.turns - 1);
        let t = r.turn(i);
        let at = self.cum[t.point] as i64;
        (s.maneuver, s.exit, s.dist_m) = (t.sign, t.exit, ((at - self.along).max(0) / 10) as u32);
        s.set_road(r.name(&t));
        if i + 1 < r.turns {
            let next = r.turn(i + 1);
            if self.cum[next.point] as i64 - at <= if r.walking() { 400 } else { 2000 } {
                s.after = next.sign;
            }
        }
        s
    }
}

/// Which way (east, north) points, in words.
fn compass(x: i64, y: i64) -> &'static str {
    let (ax, ay) = (x.abs(), y.abs());
    // within 22.5° of an axis: tan is 0.414
    if ax * 1000 < ay * 414 {
        if y > 0 { "north" } else { "south" }
    } else if ay * 1000 < ax * 414 {
        if x > 0 { "east" } else { "west" }
    } else {
        match (x > 0, y > 0) {
            (true, true) => "northeast",
            (true, false) => "southeast",
            (false, true) => "northwest",
            (false, false) => "southwest",
        }
    }
}

fn sq(v: i64) -> i64 {
    v * v
}

fn isqrt(n: i64) -> i64 {
    if n < 2 {
        return n.max(0);
    }
    let mut x = 1i64 << (64 - n.leading_zeros()).div_ceil(2);
    loop {
        let y = (x + n / x) / 2;
        if y >= x {
            return x;
        }
        x = y;
    }
}

/// zlib's CRC-32.
pub fn crc32(d: &[u8]) -> u32 {
    !d.iter().fold(!0u32, |c, &b| (0..8).fold(c ^ b as u32, |c, _| if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 }))
}

/// A route arriving in pieces: `r1B` u16 length u32 crc, `r1D` u16 offset + bytes, `r1E`.
pub struct Receiver {
    pub buf: [u8; MAX],
    len: usize,
    got: usize,
    crc: u32,
}

#[derive(PartialEq, Debug)]
pub enum Got {
    Nothing,
    /// Percent so far.
    Part(u8),
    /// `buf[..n]` is a whole route.
    Whole(usize),
    Broken,
}

impl Receiver {
    pub const fn new() -> Receiver {
        Receiver { buf: [0; MAX], len: 0, got: 0, crc: 0 }
    }
    pub fn take(&mut self, m: &[u8]) -> Got {
        let [b'r', b'1', kind, body @ ..] = m else { return Got::Nothing };
        match kind {
            b'B' if body.len() == 6 => {
                self.len = u16::from_le_bytes([body[0], body[1]]) as usize;
                (self.got, self.crc) = (0, u32::from_le_bytes([body[2], body[3], body[4], body[5]]));
                if (HEAD..=MAX).contains(&self.len) { Got::Part(0) } else { self.fail() }
            }
            b'D' if self.len > 0 && body.len() > 2 => {
                let (at, d) = (u16::from_le_bytes([body[0], body[1]]) as usize, &body[2..]);
                if at != self.got || at + d.len() > self.len {
                    return self.fail();
                }
                self.buf[at..at + d.len()].copy_from_slice(d);
                self.got += d.len();
                Got::Part((self.got * 100 / self.len) as u8)
            }
            b'E' if self.len > 0 => {
                let n = self.len;
                if self.got != n || crc32(&self.buf[..n]) != self.crc || Route::parse(&self.buf[..n]).is_none() {
                    return self.fail();
                }
                self.len = 0;
                Got::Whole(n)
            }
            _ => Got::Nothing,
        }
    }
    fn fail(&mut self) -> Got {
        self.len = 0;
        Got::Broken
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAT: i32 = 129_716_000;
    const LON: i32 = 775_946_000;

    /// North 400 m, east 300 m, north 300 m; 0.5 m a unit.
    fn sample() -> Vec<u8> {
        let pts = [(0, 0), (0, 800), (600, 800), (600, 1400i16)];
        let turns = [(1u16, man::RIGHT, 0u8, "MG Road"), (2, man::ROUNDABOUT, 2, "Residency Road"), (3, man::ARRIVE, 0, "Cafe")];
        let mut b = b"R1\x00\x05".to_vec();
        b.extend(LAT.to_le_bytes());
        b.extend(LON.to_le_bytes());
        b.extend(((12.9716f64.to_radians().cos() * 32768.0) as u16).to_le_bytes());
        b.extend(5u16.to_le_bytes());
        b.extend(200u32.to_le_bytes());
        b.extend([4, 0, 3, 0]);
        pts.iter().for_each(|p: &(i16, i16)| {
            b.extend(p.0.to_le_bytes());
            b.extend(p.1.to_le_bytes());
        });
        let mut names: Vec<u8> = Vec::new();
        for (p, m, e, n) in turns {
            b.extend(p.to_le_bytes());
            b.extend([m, e]);
            b.extend((names.len() as u16).to_le_bytes());
            b.extend([n.len() as u8, 0]);
            names.extend(n.as_bytes());
        }
        b.extend(names);
        b
    }
    fn at(e: f64, n: f64) -> (i32, i32) {
        let k = 111_195.0 / 1e7;
        (LAT + (n / k) as i32, LON + (e / k / 12.9716f64.to_radians().cos()) as i32)
    }
    fn go(t: &mut Tracker, r: &Route, e: f64, n: f64) -> State {
        let p = at(e, n);
        t.fix(r, p.0, p.1);
        t.state(r, Some((10, 0)), false)
    }

    #[test]
    fn a_trip() {
        let b = sample();
        let r = Route::parse(&b).unwrap();
        let mut t = Tracker::new();
        t.start(&r);
        let s = go(&mut t, &r, 4.0, 200.0);
        assert_eq!((s.maneuver, s.after, s.road()), (man::RIGHT, man::NONE, "MG Road"));
        assert!((199..=201).contains(&s.dist_m) && (799..=801).contains(&s.left_m), "{s:?}");
        assert_eq!((s.left_min, s.eta), (3, 603));
        let s = go(&mut t, &r, 150.0, 405.0);
        assert_eq!((s.maneuver, s.exit, s.road()), (man::ROUNDABOUT, 2, "Residency Road"));
        // four fixes off the line, then the way back to it
        for _ in 0..3 {
            assert!(!go(&mut t, &r, 100.0, 300.0).is(F_OFF));
        }
        let s = go(&mut t, &r, 100.0, 300.0);
        assert!(s.is(F_OFF) && (98..=102).contains(&s.dist_m), "{s:?}");
        assert!(!go(&mut t, &r, 200.0, 400.0).is(F_OFF));
        let s = go(&mut t, &r, 300.0, 690.0);
        assert!(s.is(F_ARRIVED));
        assert_eq!(s.road(), "Cafe");
    }

    #[test]
    fn broken_routes_are_refused() {
        let b = sample();
        for n in 0..b.len() {
            assert!(Route::parse(&b[..n]).is_none(), "{n}");
        }
        // any single byte changed: refused, or followed without a panic
        for i in 0..b.len() {
            for v in [0, 1, 0x7F, 0xFF] {
                let mut c = b.clone();
                c[i] = v;
                if let Some(r) = Route::parse(&c) {
                    let mut t = Tracker::new();
                    t.start(&r);
                    go(&mut t, &r, 4.0, 200.0);
                    t.fix(&r, i32::MIN, i32::MAX);
                    t.state(&r, None, true);
                }
            }
        }
    }

    #[test]
    fn it_arrives_in_pieces() {
        let b = sample();
        let mut rx = Receiver::new();
        let begin = [b"r1B".to_vec(), (b.len() as u16).to_le_bytes().to_vec(), crc32(&b).to_le_bytes().to_vec()].concat();
        let piece = |i: usize| [b"r1D".to_vec(), ((i * 40) as u16).to_le_bytes().to_vec(), b[i * 40..b.len().min(i * 40 + 40)].to_vec()].concat();
        let n = b.len().div_ceil(40);
        assert_eq!(rx.take(&begin), Got::Part(0));
        (0..n).for_each(|i| assert!(matches!(rx.take(&piece(i)), Got::Part(_))));
        assert_eq!(rx.take(b"r1E"), Got::Whole(b.len()));
        // a lost piece
        rx.take(&begin);
        rx.take(&piece(0));
        assert_eq!(rx.take(&piece(2)), Got::Broken);
        assert_eq!(rx.take(b"r1E"), Got::Nothing);
        assert_eq!(rx.take(b"n1S junk"), Got::Nothing);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }
}
