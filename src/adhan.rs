//! Prayer times from the sun's position: a port of adhan-js 4.4 (the library
//! the simplesolat app uses), so the API and the app give the same times.
//! adhan-js is by Batoul Apps, MIT licence: https://github.com/batoulapps/adhan-js
//!
//! Ported: angle and interval methods, Shafi'i Asr, and the default
//! high-latitude rule (where twilight lasts all night, Fajr and Isha are the
//! middle of the night). Times are milliseconds since the epoch as f64; NaN
//! means the sun doesn't rise or set that day, as in the original.
//! tests/fixtures/adhan-js.csv holds the original's answers.

use chrono::{Datelike, NaiveDate};

#[derive(Debug, Clone, Default)]
pub struct Params {
    pub fajr_angle: f64,
    pub isha_angle: f64,
    /// Minutes after sunset; 0 = use the angle.
    pub isha_interval: f64,
    /// 0 = maghrib at sunset.
    pub maghrib_angle: f64,
    /// Minutes added to fajr, sunrise, dhuhr, asr, maghrib, isha.
    pub adjustments: [f64; 6],
    /// Round up to the next minute instead of to the nearest.
    pub round_up: bool,
}

/// fajr, sunrise, dhuhr, asr, maghrib, isha.
pub fn prayer_times(lat: f64, lng: f64, date: NaiveDate, params: &Params) -> [f64; 6] {
    let tomorrow = date.succ_opt().unwrap_or(date);
    let sun = SolarTime::new(date, lat, lng);

    let dhuhr = at(date, sun.transit);
    let sunrise = at(date, sun.sunrise);
    let sunset = at(date, sun.sunset);
    let asr = at(date, sun.afternoon(1.0));
    let tomorrow_sunrise = at(tomorrow, SolarTime::new(tomorrow, lat, lng).sunrise);
    let half_night = (tomorrow_sunrise - sunset) / 1000.0 / 2.0;

    let mut fajr = at(date, sun.hour_angle(-params.fajr_angle, false));
    let safe_fajr = add_seconds(sunrise, -half_night);
    if fajr.is_nan() || safe_fajr > fajr {
        fajr = safe_fajr;
    }

    let isha = if params.isha_interval > 0.0 {
        add_seconds(sunset, params.isha_interval * 60.0)
    } else {
        let isha = at(date, sun.hour_angle(-params.isha_angle, true));
        let safe_isha = add_seconds(sunset, half_night);
        if isha.is_nan() || safe_isha < isha { safe_isha } else { isha }
    };

    let mut maghrib = sunset;
    if params.maghrib_angle != 0.0 {
        let angle_based = at(date, sun.hour_angle(-params.maghrib_angle, true));
        if sunset < angle_based && isha > angle_based {
            maghrib = angle_based;
        }
    }

    let mut times = [fajr, sunrise, dhuhr, asr, maghrib, isha];
    for (time, minutes) in times.iter_mut().zip(params.adjustments) {
        *time = rounded_minute(add_seconds(*time, minutes * 60.0), params.round_up);
    }
    times
}

/// `hours` (may be negative or over 24) after midnight UTC, to the second.
fn at(date: NaiveDate, hours: f64) -> f64 {
    let h = hours.floor();
    let m = ((hours - h) * 60.0).floor();
    let s = ((hours - (h + m / 60.0)) * 60.0 * 60.0).floor();
    let midnight = date.and_time(chrono::NaiveTime::MIN).and_utc().timestamp() as f64;
    (midnight + h * 3600.0 + m * 60.0 + s) * 1000.0
}

fn add_seconds(time: f64, seconds: f64) -> f64 {
    (time + seconds * 1000.0).trunc()
}

fn rounded_minute(time: f64, up: bool) -> f64 {
    let seconds = (time / 1000.0).floor().rem_euclid(60.0);
    let offset = if up || seconds >= 30.0 { 60.0 - seconds } else { -seconds };
    add_seconds(time, offset)
}

// The sun (Astronomical Algorithms, Jean Meeus; page numbers there).

struct SolarCoordinates {
    declination: f64,
    right_ascension: f64,
    sidereal_time: f64,
}

impl SolarCoordinates {
    fn new(julian_day: f64) -> Self {
        let t = (julian_day - 2451545.0) / 36525.0;
        let (t2, t3) = (t * t, t * t * t);
        let sin = |deg: f64| deg.to_radians().sin();
        let cos = |deg: f64| deg.to_radians().cos();

        // p. 163, 144
        let mean_sun = unwind(280.4664567 + 36000.76983 * t + 0.0003032 * t2);
        let mean_moon = unwind(218.3165 + 481267.8813 * t);
        let node = unwind(125.04452 - 1934.136261 * t + 0.0020708 * t2 + t3 / 450000.0);
        let anomaly = unwind(357.52911 + 35999.05029 * t - 0.0001537 * t2);
        // p. 164
        let center = (1.914602 - 0.004817 * t - 0.000014 * t2) * sin(anomaly)
            + (0.019993 - 0.000101 * t) * sin(2.0 * anomaly)
            + 0.000289 * sin(3.0 * anomaly);
        let omega = 125.04 - 1934.136 * t;
        let longitude = unwind(mean_sun + center - 0.00569 - 0.00478 * sin(omega)).to_radians();
        // p. 147, 165
        let mean_obliquity = 23.439291 - 0.013004167 * t - 0.0000001639 * t2 + 0.0000005036 * t3;
        let obliquity = (mean_obliquity + 0.00256 * cos(omega)).to_radians();
        let mean_sidereal = unwind(
            280.46061837 + 360.98564736629 * (t * 36525.0) + 0.000387933 * t2 - t3 / 38710000.0,
        );
        // Nutation, p. 144
        let d_psi = -17.2 / 3600.0 * sin(node)
            - 1.32 / 3600.0 * sin(2.0 * mean_sun)
            - 0.23 / 3600.0 * sin(2.0 * mean_moon)
            + 0.21 / 3600.0 * sin(2.0 * node);
        let d_epsilon = 9.2 / 3600.0 * cos(node)
            + 0.57 / 3600.0 * cos(2.0 * mean_sun)
            + 0.1 / 3600.0 * cos(2.0 * mean_moon)
            - 0.09 / 3600.0 * cos(2.0 * node);

        Self {
            declination: (obliquity.sin() * longitude.sin()).asin().to_degrees(),
            right_ascension: unwind(
                (obliquity.cos() * longitude.sin()).atan2(longitude.cos()).to_degrees(),
            ),
            // p. 88
            sidereal_time: mean_sidereal + d_psi * cos(mean_obliquity + d_epsilon),
        }
    }
}

/// Hours after midnight UTC.
struct SolarTime {
    lat: f64,
    lng: f64,
    today: SolarCoordinates,
    yesterday: SolarCoordinates,
    tomorrow: SolarCoordinates,
    approx_transit: f64,
    transit: f64,
    sunrise: f64,
    sunset: f64,
}

impl SolarTime {
    fn new(date: NaiveDate, lat: f64, lng: f64) -> Self {
        let jd = julian_day(date);
        let today = SolarCoordinates::new(jd);
        // p. 102
        let approx_transit = ((today.right_ascension - lng - today.sidereal_time) / 360.0).rem_euclid(1.0);
        let mut sun = Self {
            lat,
            lng,
            today,
            yesterday: SolarCoordinates::new(jd - 1.0),
            tomorrow: SolarCoordinates::new(jd + 1.0),
            approx_transit,
            transit: 0.0,
            sunrise: 0.0,
            sunset: 0.0,
        };
        let theta = unwind(sun.today.sidereal_time + 360.985647 * approx_transit);
        let h = quadrant_shift(theta + lng - unwind(sun.right_ascension(approx_transit)));
        sun.transit = (approx_transit + h / -360.0) * 24.0;
        sun.sunrise = sun.hour_angle(-50.0 / 60.0, false);
        sun.sunset = sun.hour_angle(-50.0 / 60.0, true);
        sun
    }

    fn right_ascension(&self, n: f64) -> f64 {
        let y = self.today.right_ascension;
        interpolate(
            y,
            unwind(y - self.yesterday.right_ascension),
            unwind(self.tomorrow.right_ascension - y),
            n,
        )
    }

    /// When the sun is at `angle` degrees above the horizon, before or after
    /// noon (p. 102). NaN if it never is.
    fn hour_angle(&self, angle: f64, after_transit: bool) -> f64 {
        let (lat, d) = (self.lat.to_radians(), self.today.declination);
        let cos_h0 = (angle.to_radians().sin() - lat.sin() * d.to_radians().sin())
            / (lat.cos() * d.to_radians().cos());
        let h0 = cos_h0.acos().to_degrees();
        let m = self.approx_transit + if after_transit { h0 } else { -h0 } / 360.0;
        let theta = unwind(self.today.sidereal_time + 360.985647 * m);
        let delta = interpolate(d, d - self.yesterday.declination, self.tomorrow.declination - d, m).to_radians();
        let h = (theta + self.lng - unwind(self.right_ascension(m))).to_radians();
        let altitude = (lat.sin() * delta.sin() + lat.cos() * delta.cos() * h.cos()).asin().to_degrees();
        let dm = (altitude - angle) / (360.0 * delta.cos() * lat.cos() * h.sin());
        (m + dm) * 24.0
    }

    /// Asr: when shadows are `shadow` times an object's length longer than
    /// at noon.
    fn afternoon(&self, shadow: f64) -> f64 {
        let noon = (self.lat - self.today.declination).abs().to_radians().tan();
        self.hour_angle((1.0 / (shadow + noon)).atan().to_degrees(), true)
    }
}

/// Between two equidistant neighbours, given the steps to each side (p. 24).
fn interpolate(y: f64, before: f64, after: f64, n: f64) -> f64 {
    y + n / 2.0 * (before + after + n * (after - before))
}

/// At 0:00 UTC (p. 60).
fn julian_day(date: NaiveDate) -> f64 {
    date.num_days_from_ce() as f64 + 1721424.5
}

fn unwind(degrees: f64) -> f64 {
    degrees - 360.0 * (degrees / 360.0).floor()
}

fn quadrant_shift(degrees: f64) -> f64 {
    if (-180.0..=180.0).contains(&degrees) {
        degrees
    } else {
        degrees - 360.0 * (degrees / 360.0).round()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every row: the original's times for a method, place and date, in
    /// minutes since the epoch ("-" where it has none). Made with adhan-js
    /// 4.4.3. ADHAN_FIXTURE points at a bigger file for a one-off check.
    #[test]
    fn test_same_times_as_adhan_js() {
        let path = std::env::var("ADHAN_FIXTURE").unwrap_or("tests/fixtures/adhan-js.csv".into());
        let text = std::fs::read_to_string(path).unwrap();
        let (mut rows, mut wrong) = (0, vec![]);
        for line in text.lines().filter(|l| !l.starts_with('#')) {
            let f: Vec<&str> = line.split(',').collect();
            let n = |i: usize| f[i].parse::<f64>().unwrap();
            let params = Params {
                fajr_angle: n(0),
                isha_angle: n(1),
                isha_interval: n(2),
                maghrib_angle: n(3),
                round_up: f[4] == "up",
                ..Default::default()
            };
            let got = prayer_times(n(5), n(6), f[7].parse().unwrap(), &params)
                .map(|t| if t.is_nan() { "-".to_string() } else { format!("{}", (t / 60000.0).floor()) });
            rows += 1;
            if got.iter().ne(f[8..14].iter()) {
                wrong.push(format!("{line}\n  got {got:?}"));
            }
        }
        assert!(rows > 100, "{rows} rows");
        assert!(wrong.is_empty(), "{} of {rows} wrong, e.g.\n{}", wrong.len(), wrong[..wrong.len().min(5)].join("\n"));
    }
}
