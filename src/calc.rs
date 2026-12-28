//! Calculated prayer times for places without an official timetable, the
//! same way the app does it (simplesolat lib/domain/adhanCalculator.ts):
//! the country's method from simplesolat-data's methods.yaml, Shafi'i Asr,
//! imsak 10 minutes before fajr, no dhuha. The times themselves come from
//! `adhan`, a port of the library the app uses.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, NaiveTime, Offset, TimeZone, Utc};
use chrono_tz::Tz;
use serde::Deserialize;

use crate::adhan::{Params, prayer_times};

/// methods.yaml: methods by name, the method of each country, the default.
#[derive(Debug, Deserialize, Clone)]
pub struct MethodsDoc {
    pub default: String,
    pub methods: HashMap<String, MethodDef>,
    pub countries: HashMap<String, String>,
}

#[derive(Debug, Deserialize, Clone)]
pub struct MethodDef {
    pub label: String,
    pub fajr_angle: f64,
    pub isha_angle: Option<f64>,
    pub isha_interval: Option<i32>,
    pub maghrib_angle: Option<f64>,
    #[serde(default)]
    pub adjustments: HashMap<String, i64>,
    pub rounding: Option<String>,
}

impl MethodsDoc {
    /// The method for a country (ISO 3166-1 alpha-2), or the default.
    pub fn method_for(&self, country: Option<&str>) -> (&str, &MethodDef) {
        let name = country
            .and_then(|c| self.countries.get(c))
            .filter(|n| self.methods.contains_key(n.as_str()))
            .unwrap_or(&self.default);
        (name.as_str(), &self.methods[name])
    }
}

fn parameters(def: &MethodDef) -> Params {
    let adj = |key: &str| def.adjustments.get(key).copied().unwrap_or(0) as f64;
    Params {
        fajr_angle: def.fajr_angle,
        isha_angle: def.isha_angle.unwrap_or(0.0),
        isha_interval: def.isha_interval.unwrap_or(0) as f64,
        maghrib_angle: def.maghrib_angle.unwrap_or(0.0),
        adjustments: ["fajr", "sunrise", "dhuhr", "asr", "maghrib", "isha"].map(adj),
        round_up: def.rounding.as_deref() == Some("up"),
    }
}

/// One calculated day, in the place's local time.
pub struct CalculatedDay {
    pub date: NaiveDate,
    pub utc_offset: String,
    pub imsak: NaiveTime,
    pub fajr: NaiveTime,
    pub syuruk: NaiveTime,
    pub dhuhr: NaiveTime,
    pub asr: NaiveTime,
    pub maghrib: NaiveTime,
    pub isha: NaiveTime,
}

/// "+08:00" for the zone's offset on that date (changes with daylight saving).
pub fn utc_offset(tz: Tz, date: NaiveDate) -> String {
    let noon = date.and_hms_opt(12, 0, 0).expect("valid time");
    let seconds = tz.from_utc_datetime(&noon).offset().fix().local_minus_utc();
    let sign = if seconds < 0 { '-' } else { '+' };
    let minutes = seconds.abs() / 60;
    format!("{sign}{:02}:{:02}", minutes / 60, minutes % 60)
}

/// None when the sun doesn't rise or set that day (near the poles).
pub fn calculate(lat: f64, lng: f64, date: NaiveDate, tz: Tz, def: &MethodDef) -> Option<CalculatedDay> {
    let times = prayer_times(lat, lng, date, &parameters(def));
    if times.iter().any(|t| !t.is_finite()) {
        return None;
    }
    let [fajr, syuruk, dhuhr, asr, maghrib, isha] =
        times.map(|t| DateTime::<Utc>::from_timestamp((t / 1000.0).floor() as i64, 0).unwrap_or_default());
    let local = |t: DateTime<Utc>| t.with_timezone(&tz).time();
    Some(CalculatedDay {
        date,
        utc_offset: utc_offset(tz, date),
        imsak: local(fajr - chrono::Duration::minutes(10)),
        fajr: local(fajr),
        syuruk: local(syuruk),
        dhuhr: local(dhuhr),
        asr: local(asr),
        maghrib: local(maghrib),
        isha: local(isha),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mwl() -> MethodDef {
        MethodDef {
            label: "Muslim World League".into(),
            fajr_angle: 18.0,
            isha_angle: Some(17.0),
            isha_interval: None,
            maghrib_angle: None,
            adjustments: HashMap::from([("dhuhr".to_string(), 1)]),
            rounding: None,
        }
    }

    #[test]
    fn test_offsets_follow_daylight_saving() {
        let nz: Tz = "Pacific/Auckland".parse().unwrap();
        assert_eq!(utc_offset(nz, NaiveDate::from_ymd_opt(2026, 11, 10).unwrap()), "+13:00");
        assert_eq!(utc_offset(nz, NaiveDate::from_ymd_opt(2026, 6, 10).unwrap()), "+12:00");
        let ny: Tz = "America/New_York".parse().unwrap();
        assert_eq!(utc_offset(ny, NaiveDate::from_ymd_opt(2026, 1, 10).unwrap()), "-05:00");
    }

    #[test]
    fn test_times_in_order_and_imsak_ten_minutes_before_fajr() {
        let tz: Tz = "Pacific/Auckland".parse().unwrap();
        let d = calculate(-36.8485, 174.7633, NaiveDate::from_ymd_opt(2026, 11, 10).unwrap(), tz, &mwl()).unwrap();
        assert!(d.imsak < d.fajr && d.fajr < d.syuruk && d.syuruk < d.dhuhr);
        assert!(d.dhuhr < d.asr && d.asr < d.maghrib && d.maghrib < d.isha);
        assert_eq!((d.fajr - d.imsak).num_minutes(), 10);
    }

    #[test]
    fn test_short_summer_nights_and_the_poles() {
        let day = |lat, lng, tz: &str, m, d| {
            calculate(lat, lng, NaiveDate::from_ymd_opt(2027, m, d).unwrap(), tz.parse().unwrap(), &mwl())
        };
        let hm = |t: NaiveTime| t.format("%H:%M").to_string();
        // London in June: no real night, so Fajr and Isha are its middle.
        let london = day(51.5, -0.12, "Europe/London", 6, 21).unwrap();
        assert_eq!((hm(london.fajr), hm(london.maghrib), hm(london.isha)), ("01:02".into(), "21:21".into(), "01:02".into()));
        // New York, a prayer at midnight UTC.
        assert_eq!(hm(day(40.71, -74.0, "America/New_York", 8, 10).unwrap().maghrib), "20:01");
        // Tromsø: the sun doesn't set.
        assert!(day(69.65, 18.95, "Europe/Oslo", 6, 21).is_none());
    }
}
