//! /v2: local "HH:MM" times, zone lookup by GPS location, and one URL per
//! kind of request (no optional query parameters).
//!
//!   POST /v2/zones/by-location                    {"lat": 3.139, "lng": 101.687}
//!   GET  /v2/zones
//!   GET  /v2/zones/{zone}
//!   GET  /v2/zones/{zone}/prayer-times/day/{YYYY-MM-DD}
//!   GET  /v2/zones/{zone}/prayer-times/month/{YYYY-MM}
//!   GET  /v2/zones/{zone}/prayer-times/year/{YYYY}
//!   GET  /v2/countries
//!   GET  /v2/countries/{country}
//!   GET  /v2/countries/{country}/zones
//!
//! Errors are {"error": {"code": "...", "message": "..."}}.

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::IntoResponse,
    routing::{get, post},
};
use chrono::{Datelike, NaiveDate, NaiveTime};
use serde::{Deserialize, Serialize};

use crate::{
    api::data_repo::{self, PrayerTimeRecord},
    routes::AppState,
    store::Index,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/zones", get(get_zones))
        .route("/zones/by-location", post(get_zone_by_location))
        .route("/prayer-times/by-location", post(get_prayer_times_by_location))
        .route("/methods", get(get_methods))
        .route("/zones/{zone}", get(get_zone))
        .route("/zones/{zone}/prayer-times/day/{date}", get(get_day))
        .route("/zones/{zone}/prayer-times/month/{month}", get(get_month))
        .route("/zones/{zone}/prayer-times/year/{year}", get(get_year))
        .route("/countries", get(get_countries))
        .route("/countries/{country}", get(get_country))
        .route("/countries/{country}/zones", get(get_country_zones))
}

// Errors

#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    code: &'static str,
    message: String,
}

impl ApiError {
    pub(super) fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
        }
    }

    pub(super) fn bad_request(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, code, message)
    }

    pub(super) fn not_found(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, code, message)
    }

    pub(super) fn data_source() -> Self {
        Self::new(
            StatusCode::BAD_GATEWAY,
            "data_source_unavailable",
            "couldn't load data from simplesolat-data; try again shortly",
        )
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> axum::response::Response {
        let body = serde_json::json!({ "error": { "code": self.code, "message": self.message } });
        (self.status, Json(body)).into_response()
    }
}

// Responses

#[derive(Debug, Serialize, Deserialize)]
pub struct Country {
    pub code: String,
    pub name: String,
    /// The authority whose timetable this is, e.g. "JAKIM".
    pub authority: String,
}

impl From<&data_repo::Country> for Country {
    fn from(c: &data_repo::Country) -> Self {
        Self {
            code: c.code.clone(),
            name: c.name.clone(),
            authority: c.source.clone(),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Zone {
    pub zone: String,
    pub country: String,
    pub state: String,
    pub location: String,
    pub timezone: String,
    pub authority: String,
}

impl Zone {
    fn new(zone: &data_repo::Zone, index: &Index) -> Self {
        Self {
            zone: zone.code.clone(),
            country: zone.country.clone(),
            state: zone.state.clone(),
            location: zone.location_today().to_string(),
            timezone: zone.timezone.clone(),
            authority: authority(index, zone),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct LocatedZone {
    #[serde(flatten)]
    pub zone: Zone,
    /// The district the location is in, from the map.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub district: Option<String>,
}

/// One day's times, local "HH:MM" in the zone's timezone.
#[derive(Debug, Serialize, Deserialize)]
pub struct PrayerTimes {
    pub date: NaiveDate,
    pub imsak: String,
    pub fajr: String,
    pub syuruk: String,
    /// Only where the authority publishes it (JAKIM, KHEU, Kemenag).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dhuha: Option<String>,
    pub dhuhr: String,
    pub asr: String,
    pub maghrib: String,
    pub isha: String,
    /// From a stand-in source until the authority publishes (replaced later).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub provisional: bool,
}

pub(super) fn hhmm(t: NaiveTime) -> String {
    t.format("%H:%M").to_string()
}

impl From<&PrayerTimeRecord> for PrayerTimes {
    fn from(r: &PrayerTimeRecord) -> Self {
        Self {
            date: r.date,
            imsak: hhmm(r.imsak),
            fajr: hhmm(r.fajr),
            syuruk: hhmm(r.syuruk),
            dhuha: r.dhuha.map(hhmm),
            dhuhr: hhmm(r.dhuhr),
            asr: hhmm(r.asr),
            maghrib: hhmm(r.maghrib),
            isha: hhmm(r.isha),
            provisional: r.provisional,
        }
    }
}

/// `data` is one object for a day, a list for a month or a year.
#[derive(Debug, Serialize, Deserialize)]
pub struct ZonePrayerTimes<T> {
    pub zone: String,
    pub timezone: String,
    pub authority: String,
    pub data: T,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct List<T> {
    pub data: Vec<T>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct One<T> {
    pub data: T,
}

// Helpers

/// The zone's own source if it has one, otherwise its country's.
pub(super) fn authority(index: &Index, zone: &data_repo::Zone) -> String {
    if let Some(source) = &zone.source {
        return source.clone();
    }
    index
        .countries
        .iter()
        .find(|c| c.code == zone.country)
        .map(|c| c.source.clone())
        .unwrap_or_default()
}

pub(super) async fn index(state: &AppState) -> Result<Arc<Index>, ApiError> {
    state.store.index().await.map_err(|e| {
        tracing::error!("failed to load zone index: {}", e);
        ApiError::data_source()
    })
}

fn find_zone<'a>(index: &'a Index, code: &str) -> Result<&'a data_repo::Zone, ApiError> {
    index.zone(code).ok_or_else(|| {
        ApiError::not_found(
            "zone_not_found",
            format!("no zone '{}'; see /v2/zones", code),
        )
    })
}

fn find_country<'a>(index: &'a Index, code: &str) -> Result<&'a data_repo::Country, ApiError> {
    index
        .countries
        .iter()
        .find(|c| c.code == code)
        .ok_or_else(|| {
            ApiError::not_found(
                "country_not_found",
                format!("no country '{}'; see /v2/countries", code),
            )
        })
}

pub(super) async fn times(
    state: &AppState,
    zone: &data_repo::Zone,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Vec<PrayerTimes>, ApiError> {
    let records = state
        .store
        .prayer_times(zone, from, to)
        .await
        .map_err(|e| {
            tracing::error!("fetching prayer times for zone {} failed: {}", zone.code, e);
            ApiError::data_source()
        })?;
    if records.is_empty() {
        return Err(ApiError::not_found(
            "no_prayer_times",
            format!(
                "no prayer times for {} from {} to {} yet",
                zone.code, from, to
            ),
        ));
    }
    Ok(records.iter().map(PrayerTimes::from).collect())
}

pub(super) fn parse_date(s: &str) -> Result<NaiveDate, ApiError> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|_| {
        ApiError::bad_request("invalid_date", "date must be YYYY-MM-DD, e.g. 2026-10-25")
    })
}

/// First and last day of a "YYYY-MM" month.
pub(super) fn parse_month(s: &str) -> Result<(NaiveDate, NaiveDate), ApiError> {
    let bad = || ApiError::bad_request("invalid_month", "month must be YYYY-MM, e.g. 2026-10");
    let (y, m) = s.split_once('-').ok_or_else(bad)?;
    if y.len() != 4 || m.len() != 2 {
        return Err(bad());
    }
    let first = NaiveDate::from_ymd_opt(
        y.parse().map_err(|_| bad())?,
        m.parse().map_err(|_| bad())?,
        1,
    )
    .ok_or_else(bad)?;
    let next = if first.month() == 12 {
        NaiveDate::from_ymd_opt(first.year() + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(first.year(), first.month() + 1, 1)
    }
    .ok_or_else(bad)?;
    Ok((first, next.pred_opt().ok_or_else(bad)?))
}

fn parse_year(s: &str) -> Result<(NaiveDate, NaiveDate), ApiError> {
    let bad = || ApiError::bad_request("invalid_year", "year must be YYYY, e.g. 2026");
    if s.len() != 4 {
        return Err(bad());
    }
    let year: i32 = s.parse().map_err(|_| bad())?;
    Ok((
        NaiveDate::from_ymd_opt(year, 1, 1).ok_or_else(bad)?,
        NaiveDate::from_ymd_opt(year, 12, 31).ok_or_else(bad)?,
    ))
}

// Handlers

async fn get_countries(State(state): State<AppState>) -> Result<Json<List<Country>>, ApiError> {
    let index = index(&state).await?;
    Ok(Json(List {
        data: index.countries.iter().map(Country::from).collect(),
    }))
}

async fn get_country(
    State(state): State<AppState>,
    Path(country): Path<String>,
) -> Result<Json<One<Country>>, ApiError> {
    let index = index(&state).await?;
    Ok(Json(One {
        data: find_country(&index, &country)?.into(),
    }))
}

async fn get_country_zones(
    State(state): State<AppState>,
    Path(country): Path<String>,
) -> Result<Json<List<Zone>>, ApiError> {
    let index = index(&state).await?;
    find_country(&index, &country)?;
    Ok(Json(List {
        data: index
            .zones
            .iter()
            .filter(|z| z.country == country && !z.hidden)
            .map(|z| Zone::new(z, &index))
            .collect(),
    }))
}

async fn get_zones(State(state): State<AppState>) -> Result<Json<List<Zone>>, ApiError> {
    let index = index(&state).await?;
    Ok(Json(List {
        data: index
            .zones
            .iter()
            .filter(|z| !z.hidden)
            .map(|z| Zone::new(z, &index))
            .collect(),
    }))
}

async fn get_zone(
    State(state): State<AppState>,
    Path(zone): Path<String>,
) -> Result<Json<One<Zone>>, ApiError> {
    let index = index(&state).await?;
    Ok(Json(One {
        data: Zone::new(find_zone(&index, &zone)?, &index),
    }))
}

#[derive(Debug, Deserialize)]
pub struct Location {
    pub lat: f64,
    pub lng: f64,
    /// "YYYY-MM-DD": the zone in force on that date (zones can be redrawn
    /// from a date). Default: today in the country.
    pub date: Option<String>,
}

/// POST so the location stays out of URLs, caches and access logs; it is
/// never logged here either.
async fn get_zone_by_location(
    State(state): State<AppState>,
    body: Result<Json<Location>, JsonRejection>,
) -> Result<Json<One<LocatedZone>>, ApiError> {
    let Json(Location { lat, lng, date }) = body.map_err(|_| {
        ApiError::bad_request(
            "invalid_location",
            "send JSON like {\"lat\": 3.139, \"lng\": 101.687} (optionally with \"date\": \"2027-01-01\")",
        )
    })?;
    let date = date.as_deref().map(parse_date).transpose()?;
    if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lng) {
        return Err(ApiError::bad_request(
            "invalid_location",
            "lat must be -90 to 90 and lng -180 to 180",
        ));
    }

    let index = index(&state).await?;
    let maps = state.store.maps().await.map_err(|e| {
        tracing::error!("failed to load maps: {}", e);
        ApiError::data_source()
    })?;
    let located = maps.locate(lat, lng, date).ok_or_else(|| {
        ApiError::not_found(
            "no_official_zone",
            "this location isn't in an official zone; see /v2/countries for the countries covered",
        )
    })?;
    let zone = find_zone(&index, &located.zone)?;
    Ok(Json(One {
        data: LocatedZone {
            zone: Zone {
                state: located.state,
                location: zone.location_on(date.unwrap_or_else(|| zone.today())).to_string(),
                ..Zone::new(zone, &index)
            },
            district: located.district,
        },
    }))
}

async fn get_day(
    State(state): State<AppState>,
    Path((zone, date)): Path<(String, String)>,
) -> Result<Json<ZonePrayerTimes<PrayerTimes>>, ApiError> {
    let date = parse_date(&date)?;
    let index = index(&state).await?;
    let zone = find_zone(&index, &zone)?;
    let mut days = times(&state, zone, date, date).await?;
    Ok(Json(ZonePrayerTimes {
        zone: zone.code.clone(),
        timezone: zone.timezone.clone(),
        authority: authority(&index, zone),
        data: days.remove(0),
    }))
}

async fn get_range(
    state: &AppState,
    zone: &str,
    (from, to): (NaiveDate, NaiveDate),
) -> Result<Json<ZonePrayerTimes<Vec<PrayerTimes>>>, ApiError> {
    let index = index(state).await?;
    let zone = find_zone(&index, zone)?;
    let data = times(state, zone, from, to).await?;
    Ok(Json(ZonePrayerTimes {
        zone: zone.code.clone(),
        timezone: zone.timezone.clone(),
        authority: authority(&index, zone),
        data,
    }))
}

async fn get_month(
    State(state): State<AppState>,
    Path((zone, month)): Path<(String, String)>,
) -> Result<Json<ZonePrayerTimes<Vec<PrayerTimes>>>, ApiError> {
    get_range(&state, &zone, parse_month(&month)?).await
}

async fn get_year(
    State(state): State<AppState>,
    Path((zone, year)): Path<(String, String)>,
) -> Result<Json<ZonePrayerTimes<Vec<PrayerTimes>>>, ApiError> {
    get_range(&state, &zone, parse_year(&year)?).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn test_authority_prefers_the_zones_own_source() {
        let country = data_repo::Country {
            code: "MY".into(),
            name: "Malaysia".into(),
            source: "JAKIM".into(),
            geojson: String::new(),
            mapping: String::new(),
            shape_property: "shapeName".into(),
            maps: vec![],
        };
        let zone = |code: &str, source: Option<&str>| data_repo::Zone {
            code: code.into(),
            country: "MY".into(),
            state: "Selangor".into(),
            location: "Petaling".into(),
            timezone: "Asia/Kuala_Lumpur".into(),
            source: source.map(Into::into),
            renamed: vec![],
            hidden: false,
            files: vec![],
        };
        let jakim = zone("SGR01", None);
        let mufti = zone("MFSGR03", Some("Mufti Selangor"));
        let index = Index::new(vec![country], vec![jakim.clone(), mufti.clone()]);
        assert_eq!(authority(&index, &jakim), "JAKIM");
        assert_eq!(authority(&index, &mufti), "Mufti Selangor");
    }

    #[test]
    fn test_parse_month() {
        assert_eq!(
            parse_month("2026-02").unwrap(),
            (d(2026, 2, 1), d(2026, 2, 28))
        );
        assert_eq!(
            parse_month("2026-12").unwrap(),
            (d(2026, 12, 1), d(2026, 12, 31))
        );
        assert_eq!(parse_month("2028-02").unwrap().1, d(2028, 2, 29));
        for bad in [
            "2026-13",
            "2026-1",
            "26-10",
            "2026/10",
            "2026-10-01",
            "abcd-ef",
        ] {
            assert_eq!(
                parse_month(bad).unwrap_err().code,
                "invalid_month",
                "{}",
                bad
            );
        }
    }

    #[test]
    fn test_parse_year_and_date() {
        assert_eq!(
            parse_year("2026").unwrap(),
            (d(2026, 1, 1), d(2026, 12, 31))
        );
        assert_eq!(parse_year("26").unwrap_err().code, "invalid_year");
        assert_eq!(parse_date("2026-10-25").unwrap(), d(2026, 10, 25));
        assert_eq!(parse_date("2026-02-30").unwrap_err().code, "invalid_date");
    }
}

// Prayer times for any location: official where a zone covers it, calculated
// (like the app) everywhere else.

static TZ_FINDER: std::sync::LazyLock<tzf_rs::DefaultFinder> =
    std::sync::LazyLock::new(tzf_rs::DefaultFinder::new);

#[derive(Debug, Deserialize)]
pub struct TimesAtLocation {
    pub lat: f64,
    pub lng: f64,
    pub date: Option<String>,
    pub month: Option<String>,
}

/// A day's times plus the zone's UTC offset that day ("+08:00"), so an app
/// can turn date + HH:MM into an exact moment, daylight saving included.
#[derive(Debug, Serialize, Deserialize)]
pub struct DayAtLocation {
    pub date: NaiveDate,
    pub utc_offset: String,
    #[serde(flatten)]
    pub times: PrayerTimesNoDate,
}

/// PrayerTimes without the date (it's on DayAtLocation).
#[derive(Debug, Serialize, Deserialize)]
pub struct PrayerTimesNoDate {
    pub imsak: String,
    pub fajr: String,
    pub syuruk: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dhuha: Option<String>,
    pub dhuhr: String,
    pub asr: String,
    pub maghrib: String,
    pub isha: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub provisional: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MethodInfo {
    pub code: String,
    pub label: String,
    pub fajr_angle: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub isha_angle: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub isha_interval: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maghrib_angle: Option<f64>,
    pub asr: String,
}

impl MethodInfo {
    fn new(code: &str, def: &crate::calc::MethodDef) -> Self {
        Self {
            code: code.to_string(),
            label: def.label.clone(),
            fajr_angle: def.fajr_angle,
            isha_angle: def.isha_angle,
            isha_interval: def.isha_interval,
            maghrib_angle: def.maghrib_angle,
            asr: "shafi".to_string(),
        }
    }
}

/// `source` is "official" (zone, authority) or "calculated" (method).
#[derive(Debug, Serialize, Deserialize)]
pub struct PrayerTimesAtLocation {
    pub source: String,
    pub zone: Option<String>,
    pub country: Option<String>,
    pub country_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    pub timezone: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authority: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<MethodInfo>,
    /// Only where the state's own times differ from these: where to get them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub data: Vec<DayAtLocation>,
}

/// v2 follows JAKIM in Malaysia. Where the state authority's times (v3)
/// differ on these days, a note that says so. Never fails the request.
async fn state_note(
    state: &AppState,
    index: &Index,
    maps: &crate::store::Maps,
    (lat, lng): (f64, f64),
    zone: &data_repo::Zone,
    days: &[PrayerTimes],
) -> Option<String> {
    let (from, to) = (days.first()?.date, days.last()?.date);
    let crate::store::LocatedArea::Area(id) = maps.locate_area(lat, lng, from)? else {
        return None;
    };
    let area = index.area(&id)?;
    // The same timetable: nothing to compare. (A different one can still be
    // JAKIM's: the mufti puts Igan in the zone next door.)
    if area.zone_on(from)? == zone.code {
        return None;
    }
    let file = data_repo::Zone { code: area.id.clone(), files: vec![], ..zone.clone() };
    let theirs = state.store.prayer_times(&file, from, to).await.ok()?;
    let differ = theirs.iter().map(PrayerTimes::from).any(|t| {
        days.iter().any(|d| {
            d.date == t.date
                && [&d.imsak, &d.fajr, &d.syuruk, &d.dhuhr, &d.asr, &d.maghrib, &d.isha]
                    != [&t.imsak, &t.fajr, &t.syuruk, &t.dhuhr, &t.asr, &t.maghrib, &t.isha]
        })
    });
    differ.then(|| {
        format!(
            "These are the times of JAKIM's zone {}. The state religious authority's times for this place are different: get them from /v3/prayer-times/by-location",
            zone.code
        )
    })
}

pub(super) fn day_at(times: PrayerTimes, tz: chrono_tz::Tz) -> DayAtLocation {
    DayAtLocation {
        date: times.date,
        utc_offset: crate::calc::utc_offset(tz, times.date),
        times: PrayerTimesNoDate {
            imsak: times.imsak,
            fajr: times.fajr,
            syuruk: times.syuruk,
            dhuha: times.dhuha,
            dhuhr: times.dhuhr,
            asr: times.asr,
            maghrib: times.maghrib,
            isha: times.isha,
            provisional: times.provisional,
        },
    }
}

pub(super) struct Calculated {
    pub country: Option<crate::store::WorldCountry>,
    pub method: MethodInfo,
    pub tz: chrono_tz::Tz,
    pub data: Vec<DayAtLocation>,
}

/// Times for a place outside the official zones, by its country's method.
pub(super) fn calculate_at(
    maps: &crate::store::Maps,
    lat: f64,
    lng: f64,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Calculated, ApiError> {
    let country = maps.country(lat, lng);
    let (code, def) = maps.methods.method_for(country.as_ref().map(|c| c.code.as_str()));
    let tz: chrono_tz::Tz = TZ_FINDER.get_tz_name(lng, lat).parse().unwrap_or(chrono_tz::UTC);
    let mut data = Vec::new();
    for date in from.iter_days().take_while(|d| *d <= to) {
        let calculated = crate::calc::calculate(lat, lng, date, tz, def);
        data.extend(calculated.map(|day| DayAtLocation {
            date: day.date,
            utc_offset: day.utc_offset,
            times: PrayerTimesNoDate {
                imsak: hhmm(day.imsak),
                fajr: hhmm(day.fajr),
                syuruk: hhmm(day.syuruk),
                dhuha: None,
                dhuhr: hhmm(day.dhuhr),
                asr: hhmm(day.asr),
                maghrib: hhmm(day.maghrib),
                isha: hhmm(day.isha),
                provisional: false,
            },
        }));
    }
    if data.is_empty() {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "cannot_calculate",
            "the sun doesn't rise or set here then, so the prayer times can't be calculated",
        ));
    }
    Ok(Calculated { country, method: MethodInfo::new(code, def), tz, data })
}

/// POST so the location stays out of URLs and logs, like by-location.
async fn get_prayer_times_by_location(
    State(state): State<AppState>,
    body: Result<Json<TimesAtLocation>, JsonRejection>,
) -> Result<Json<PrayerTimesAtLocation>, ApiError> {
    let bad = || {
        ApiError::bad_request(
            "invalid_request",
            "send JSON like {\"lat\": 3.139, \"lng\": 101.687, \"date\": \"2026-11-10\"} or with \"month\": \"2026-11\"",
        )
    };
    let Json(req) = body.map_err(|_| bad())?;
    if !(-90.0..=90.0).contains(&req.lat) || !(-180.0..=180.0).contains(&req.lng) {
        return Err(ApiError::bad_request(
            "invalid_location",
            "lat must be -90 to 90 and lng -180 to 180",
        ));
    }
    let (from, to) = match (&req.date, &req.month) {
        (Some(d), None) => {
            let d = parse_date(d)?;
            (d, d)
        }
        (None, Some(m)) => parse_month(m)?,
        _ => return Err(bad()),
    };

    let index = index(&state).await?;
    let maps = state.store.maps().await.map_err(|e| {
        tracing::error!("failed to load maps: {}", e);
        ApiError::data_source()
    })?;

    // The zone in force on the first requested day (a month never spans a
    // map change: they start on the 1st).
    if let Some(located) = maps.locate(req.lat, req.lng, Some(from)) {
        let zone = find_zone(&index, &located.zone)?;
        let tz = zone.tz();
        let days = times(&state, zone, from, to).await?;
        let note = state_note(&state, &index, &maps, (req.lat, req.lng), zone, &days).await;
        let country = find_country(&index, &zone.country).ok();
        return Ok(Json(PrayerTimesAtLocation {
            source: "official".to_string(),
            zone: Some(zone.code.clone()),
            country: Some(zone.country.clone()),
            country_name: country.map(|c| c.name.clone()),
            state: Some(located.state),
            location: Some(zone.location_on(from).to_string()),
            timezone: zone.timezone.clone(),
            authority: Some(authority(&index, zone)),
            method: None,
            note,
            data: days.into_iter().map(|d| day_at(d, tz)).collect(),
        }));
    }

    let Calculated { country, method, tz, data } = calculate_at(&maps, req.lat, req.lng, from, to)?;
    Ok(Json(PrayerTimesAtLocation {
        source: "calculated".to_string(),
        zone: None,
        country: country.as_ref().map(|c| c.code.clone()),
        country_name: country.map(|c| c.name),
        state: None,
        location: None,
        timezone: tz.name().to_string(),
        authority: None,
        method: Some(method),
        note: None,
        data,
    }))
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MethodsList {
    pub default: String,
    pub methods: Vec<MethodInfo>,
    /// Country (ISO 3166-1 alpha-2) -> method code, where not the default.
    pub countries: std::collections::BTreeMap<String, String>,
}

async fn get_methods(State(state): State<AppState>) -> Result<Json<MethodsList>, ApiError> {
    let maps = state.store.maps().await.map_err(|e| {
        tracing::error!("failed to load maps: {}", e);
        ApiError::data_source()
    })?;
    let m = &maps.methods;
    let mut methods: Vec<MethodInfo> = m.methods.iter().map(|(k, v)| MethodInfo::new(k, v)).collect();
    methods.sort_by(|a, b| a.code.cmp(&b.code));
    Ok(Json(MethodsList {
        default: m.default.clone(),
        methods,
        countries: m.countries.clone().into_iter().collect(),
    }))
}
