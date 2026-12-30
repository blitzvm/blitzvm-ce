//! When the sun rises and sets.
//
// A port of `astro.c` of timelib, Copyright (c) 2015-2023 Derick Rethans and
// contributors, under the MIT License (see THIRD_PARTY_NOTICES.md). The
// algorithms are from "sunriset.c" by Paul Schlyter, released to the public
// domain.
use super::tm::update_ts;
use super::*;

const RADEG: f64 = 180.0 / std::f64::consts::PI;

fn sind(x: f64) -> f64 {
    (x / RADEG).sin()
}

fn cosd(x: f64) -> f64 {
    (x / RADEG).cos()
}

fn atan2d(y: f64, x: f64) -> f64 {
    RADEG * y.atan2(x)
}

/// An angle within one turn.
fn revolution(x: f64) -> f64 {
    x - 360.0 * (x / 360.0).floor()
}

fn rev180(x: f64) -> f64 {
    x - 360.0 * (x / 360.0 + 0.5).floor()
}

/// Right ascension, declination and distance of the sun on day `d`.
fn sun_position(d: f64) -> (f64, f64, f64) {
    let anomaly = revolution(356.0470 + 0.985_600_258_5 * d);
    let perihelion = 282.9404 + 4.70935E-5 * d;
    let e = 0.016709 - 1.151E-9 * d;
    let eccentric = anomaly + e * RADEG * sind(anomaly) * (1.0 + e * cosd(anomaly));
    let x = cosd(eccentric) - e;
    let y = (1.0 - e * e).sqrt() * sind(eccentric);
    let r = (x * x + y * y).sqrt();
    let mut longitude = atan2d(y, x) + perihelion;
    if longitude >= 360.0 {
        longitude -= 360.0;
    }
    let x = r * cosd(longitude);
    let y = r * sind(longitude);
    let obliquity = 23.4393 - 3.563E-7 * d;
    let z = y * sind(obliquity);
    let y = y * cosd(obliquity);
    (atan2d(y, x), atan2d(z, (x * x + y * y).sqrt()), r)
}

pub struct Sun {
    /// -1 if the sun stays below the altitude, 1 if above, 0 otherwise.
    pub state: i32,
    pub rise: i64,
    pub set: i64,
    pub transit: i64,
    /// Hours UTC of rise and set.
    pub rise_hours: f64,
    pub set_hours: f64,
}

/// `local` gives the day; `altitude` is that of the sun above the horizon.
pub fn rise_set(local: &Time, longitude: f64, latitude: f64, mut altitude: f64, upper_limb: bool) -> Sun {
    let mut noon = local.clone();
    (noon.h, noon.i, noon.s) = (12, 0, 0);
    update_ts(&mut noon, None);
    let mut midnight = Time { y: noon.y, m: noon.m, d: noon.d, ..Time::default() };
    update_ts(&mut midnight, None);
    let start = midnight.sse;
    // Days since 2000 January 0.0, at noon local mean solar time.
    let d = start as f64 / 86_400.0 + 2_440_587.5 - 2_451_545.0 + 2.0 - longitude / 360.0;
    let sidereal = revolution(revolution(180.0 + 356.0470 + 282.9404 + (0.985_600_258_5 + 4.70935E-5) * d) + 180.0 + longitude);
    let (ascension, declination, distance) = sun_position(d);
    let south = 12.0 - rev180(sidereal - ascension) / 15.0;
    if upper_limb {
        altitude -= 0.2666 / distance;
    }
    let cost = (sind(altitude) - sind(latitude) * sind(declination)) / (cosd(latitude) * cosd(declination));
    let at = |hours: f64| (hours * 3600.0 + start as f64) as i64;
    let transit = (start as f64 + south * 3600.0) as i64;
    let (state, rise, set, rise_hours, set_hours) = if cost >= 1.0 {
        (-1, transit, transit, 0.0, 0.0)
    } else if cost <= -1.0 {
        (1, noon.sse - 12 * 3600, noon.sse + 12 * 3600, 0.0, 0.0)
    } else {
        let arc = RADEG * cost.acos() / 15.0;
        (0, at(south - arc), at(south + arc), south - arc, south + arc)
    };
    Sun { state, rise, set, transit, rise_hours, set_hours }
}
