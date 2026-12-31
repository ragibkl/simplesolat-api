//! /v3: location in, prayer times out, with permanent area IDs.
//!
//!   POST /v3/prayer-times/by-location    {"lat": 4.4, "lng": 114.0, "month": "2027-01"}
//!   GET  /v3/areas/{id}/prayer-times/month/{YYYY-MM}
//!
//! Made hard to misuse: no call returns a zone without its times, and
//! Malaysia's answers carry our own area ID (MY-SWK-MIRI) instead of a JAKIM
//! code, whose meaning changes. The times are JAKIM's, plus places it has no
//! zone for (the top of Penang Hill).
//! Errors are the same as v2's.

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    routing::{get, post},
};
use chrono::{Days, NaiveDate, Utc};
use serde::Serialize;

use crate::{
    api::data_repo,
    routes::{
        AppState,
        v2::{
            ApiError, Calculated, DayAtLocation, MethodInfo, TimesAtLocation, authority,
            calculate_at, day_at, index, parse_date, parse_month, times,
        },
    },
    store::{Index, LocatedArea},
};

/// How long an app may keep an answer before asking again.
const CHECK_AGAIN_DAYS: u64 = 7;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/prayer-times/by-location", post(get_by_location))
        .route("/areas/{id}/prayer-times/month/{month}", get(get_area_month))
        .fallback(unknown_path)
        .method_not_allowed_fallback(wrong_method)
}

async fn unknown_path() -> ApiError {
    ApiError::not_found(
        "unknown_path",
        "v3 has POST /v3/prayer-times/by-location and GET /v3/areas/{id}/prayer-times/month/{YYYY-MM}",
    )
}

async fn wrong_method() -> ApiError {
    ApiError::new(
        StatusCode::METHOD_NOT_ALLOWED,
        "method_not_allowed",
        "use POST for /v3/prayer-times/by-location and GET for /v3/areas/{id}/prayer-times/month/{YYYY-MM}",
    )
}

#[derive(Debug, Serialize)]
pub struct Country {
    pub code: String,
    pub name: String,
}

#[derive(Debug, Serialize)]
pub struct Area {
    pub id: String,
    pub name: String,
    pub state: String,
}

#[derive(Debug, Serialize)]
pub struct Day {
    pub date: NaiveDate,
    pub utc_offset: String,
    pub imsak: String,
    pub fajr: String,
    pub syuruk: String,
    /// Null where the authority doesn't publish it.
    pub dhuha: Option<String>,
    pub dhuhr: String,
    pub asr: String,
    pub maghrib: String,
    pub isha: String,
    /// From a stand-in source until the authority publishes.
    pub provisional: bool,
}

impl From<DayAtLocation> for Day {
    fn from(d: DayAtLocation) -> Self {
        let t = d.times;
        Self {
            date: d.date,
            utc_offset: d.utc_offset,
            imsak: t.imsak,
            fajr: t.fajr,
            syuruk: t.syuruk,
            dhuha: t.dhuha,
            dhuhr: t.dhuhr,
            asr: t.asr,
            maghrib: t.maghrib,
            isha: t.isha,
            provisional: t.provisional,
        }
    }
}

/// Every field is always there; the ones that don't apply are null.
#[derive(Debug, Serialize)]
pub struct Answer {
    /// "official" (area, authority) or "calculated" (method).
    pub source: &'static str,
    /// Null at sea and where the world map has no country code.
    pub country: Option<Country>,
    pub area: Option<Area>,
    pub authority: Option<String>,
    pub method: Option<MethodInfo>,
    pub timezone: String,
    /// Ask again, with the location, once this date has passed: times get
    /// corrected and areas get split.
    pub check_again_after: NaiveDate,
    pub days: Vec<Day>,
}

fn check_again_after(tz: chrono_tz::Tz) -> NaiveDate {
    Utc::now().with_timezone(&tz).date_naive() + Days::new(CHECK_AGAIN_DAYS)
}

/// An area and the zone that has its times.
struct Found {
    area: Area,
    /// Where its month files are: the area's own for a country with an area
    /// table, otherwise the zone's.
    files: data_repo::Zone,
    authority: String,
}

/// An area from a country's table. `date` picks the authority: the one it
/// follows then (a month that changes source midway names the first).
fn from_table(index: &Index, area: &data_repo::Area, date: NaiveDate) -> Result<Found, ApiError> {
    let zone = area.zone_on(date).and_then(|z| index.zone(z)).ok_or_else(|| {
        tracing::error!("area {} follows an unknown zone", area.id);
        ApiError::data_source()
    })?;
    Ok(Found {
        area: Area {
            id: area.id.clone(),
            name: area.name.clone(),
            state: area.state.clone(),
        },
        files: data_repo::Zone {
            code: area.id.clone(),
            files: vec![],
            ..zone.clone()
        },
        authority: authority(index, zone),
    })
}

/// A zone of a country without an area table: its code is the area ID.
fn from_zone(index: &Index, zone: &data_repo::Zone, date: NaiveDate) -> Found {
    Found {
        area: Area {
            id: zone.code.clone(),
            name: zone.location_on(date).to_string(),
            // Not the map's spelling, which can differ (KONYA for Konya).
            state: zone.state.clone(),
        },
        files: zone.clone(),
        authority: authority(index, zone),
    }
}

async fn answer(
    state: &AppState,
    index: &Index,
    found: Found,
    (from, to): (NaiveDate, NaiveDate),
) -> Result<Json<Answer>, ApiError> {
    let tz = found.files.tz();
    let days = times(state, &found.files, from, to).await?;
    let country = index.countries.iter().find(|c| c.code == found.files.country);
    Ok(Json(Answer {
        source: "official",
        country: country.map(|c| Country {
            code: c.code.clone(),
            name: c.name.clone(),
        }),
        area: Some(found.area),
        authority: Some(found.authority),
        method: None,
        timezone: found.files.timezone.clone(),
        check_again_after: check_again_after(tz),
        days: days.into_iter().map(|d| day_at(d, tz).into()).collect(),
    }))
}

/// POST so the location stays out of URLs, caches and logs.
async fn get_by_location(
    State(state): State<AppState>,
    body: Result<Json<TimesAtLocation>, JsonRejection>,
) -> Result<Json<Answer>, ApiError> {
    let bad = || {
        ApiError::bad_request(
            "invalid_request",
            "send JSON like {\"lat\": 3.139, \"lng\": 101.687, \"month\": \"2027-01\"} or with \"date\": \"2027-01-15\"",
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

    // The maps and the lists refresh one after the other, so for a moment a
    // map can name something the list doesn't have.
    let missing = |what: &str| {
        tracing::error!("the map names {}, which isn't listed", what);
        ApiError::data_source()
    };
    let found = match maps.locate_area(req.lat, req.lng, from) {
        Some(LocatedArea::Area(id)) => {
            let area = index.area(&id).ok_or_else(|| missing(&id))?;
            from_table(&index, area, from)?
        }
        Some(LocatedArea::Zone(located)) => {
            let zone = index.zone(&located.zone).ok_or_else(|| missing(&located.zone))?;
            from_zone(&index, zone, from)
        }
        None => {
            let Calculated { country, method, tz, data } =
                calculate_at(&maps, req.lat, req.lng, from, to)?;
            return Ok(Json(Answer {
                source: "calculated",
                country: country.map(|c| Country { code: c.code, name: c.name }),
                area: None,
                authority: None,
                method: Some(method),
                timezone: tz.name().to_string(),
                check_again_after: check_again_after(tz),
                days: data.into_iter().map(Day::from).collect(),
            }));
        }
    };
    answer(&state, &index, found, (from, to)).await
}

/// For an app that kept an area ID, e.g. for a place its user chose.
async fn get_area_month(
    State(state): State<AppState>,
    Path((id, month)): Path<(String, String)>,
) -> Result<Json<Answer>, ApiError> {
    let (from, to) = parse_month(&month)?;
    let index = index(&state).await?;
    let found = if let Some(area) = index.area(&id) {
        from_table(&index, area, from)?
    } else {
        match index.zone(&id) {
            Some(zone) if !index.has_areas(&zone.country) => from_zone(&index, zone, from),
            Some(_) => {
                return Err(ApiError::not_found(
                    "area_not_found",
                    format!("'{id}' is a zone code, not an area ID: get the ID from /v3/prayer-times/by-location"),
                ));
            }
            None => {
                return Err(ApiError::not_found(
                    "area_not_found",
                    format!("no area '{id}': get the ID from /v3/prayer-times/by-location"),
                ));
            }
        }
    };
    answer(&state, &index, found, (from, to)).await
}
