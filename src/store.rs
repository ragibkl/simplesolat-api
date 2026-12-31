//! In-memory view of the simplesolat-data CDN.
//!
//! Everything is fetched on demand by the request that needs it and cached
//! with a TTL. Concurrent requests for the same thing share one fetch.
//!
//! In the background, `watch_version` polls the CDN's small version.json and
//! refreshes what changed, so a data change shows within minutes; the TTLs
//! are the fallback when that file can't be read.
//!
//! - Zone index (countries.yaml + zones/*.yaml): one entry, `index_ttl`. If a
//!   reload fails, the last good index keeps being served.
//! - Prayer times: one entry per month file. A found month is cached for
//!   `month_ttl`; a 404 (month not published yet) is cached as empty for the
//!   shorter `missing_ttl`, so newly published months show up sooner. Errors
//!   are never cached: if a refetch fails, the last good copy (kept for
//!   `STALE_RETENTION`) is served instead.
//! - Maps (each country's GeoJSON + mapping, for finding the zone of a GPS
//!   location): loaded together at startup, kept like the
//!   zone index (`index_ttl`, last good copy on failure). About 28 MB of
//!   GeoJSON in all; Turkey's is the largest. A country with dated `maps`
//!   keeps every version (a GeoJSON shared by versions is loaded once), and a
//!   lookup uses the version in force on its date.

use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

use chrono::{Datelike, NaiveDate, Utc};
use futures::{StreamExt, future, stream};
use moka::{Expiry, future::Cache};
use tokio::sync::{Mutex, RwLock};

use crate::api::data_repo::{self, Area, Country, DataVersion, Error, MappingEntry, PrayerTimeRecord, Zone};
use crate::geo::Shapes;

/// How long a month's last good copy is kept to serve when refetching fails.
const STALE_RETENTION: Duration = Duration::from_secs(30 * 86400);
/// No official times are older than this.
const FIRST_YEAR: i32 = 2020;
/// Month cache size. A month file is ~3 KB of JSON: tens of MB per cache.
const MONTH_CACHE_CAPACITY: u64 = 20_000;
/// How many country zone files an index refresh fetches in parallel.
const ZONE_FETCH_CONCURRENCY: usize = 4;

pub struct Index {
    /// Sorted by code.
    pub countries: Vec<Country>,
    /// Sorted by zone code.
    pub zones: Vec<Zone>,
    by_code: HashMap<String, usize>,
    /// Areas by ID, for the countries that have an area table.
    areas: HashMap<String, Area>,
}

impl Index {
    pub(crate) fn new(mut countries: Vec<Country>, mut zones: Vec<Zone>) -> Self {
        countries.sort_by(|a, b| a.code.cmp(&b.code));
        zones.sort_by(|a, b| a.code.cmp(&b.code));
        let by_code = zones
            .iter()
            .enumerate()
            .map(|(i, z)| (z.code.clone(), i))
            .collect();
        Self {
            countries,
            zones,
            by_code,
            areas: HashMap::new(),
        }
    }

    pub(crate) fn with_areas(mut self, areas: Vec<Area>) -> Self {
        self.areas = areas.into_iter().map(|a| (a.id.clone(), a)).collect();
        self
    }

    pub fn area(&self, id: &str) -> Option<&Area> {
        self.areas.get(id)
    }

    /// Whether the country has an area table (its zone codes aren't IDs).
    pub fn has_areas(&self, country: &str) -> bool {
        self.areas.values().any(|a| a.country == country)
    }

    pub fn zone(&self, code: &str) -> Option<&Zone> {
        self.by_code.get(code).map(|&i| &self.zones[i])
    }
}

/// One country's map and its district-to-zone mapping, by date.
struct CountryMap {
    code: String,
    shape_property: String,
    /// For "today" when a lookup gives no date (the country's first zone's).
    tz: chrono_tz::Tz,
    /// Sorted by `from`; `from: None` means every date.
    versions: Vec<MapVersion>,
}

struct MapVersion {
    from: Option<NaiveDate>,
    shapes: Arc<Shapes>,
    mapping: HashMap<String, MappingEntry>,
}

impl CountryMap {
    /// The version in force on `date`: the last one starting on or before
    /// it (the first one for earlier dates).
    fn version(&self, date: NaiveDate) -> &MapVersion {
        self.versions
            .iter()
            .rev()
            .find(|v| v.from.is_none_or(|from| from <= date))
            .unwrap_or(&self.versions[0])
    }
}

/// The world map in simplesolat-data (Natural Earth countries, ISO_A2 and
/// NAME), for the country of a location outside the official zones.
const WORLD_MAP: &str = "geojson/world-adm0-20261028.json";
/// Like the app: small islands and some shores fall outside the world map
/// (Manama, Malé), so take the nearest country within about 20 km.
const COUNTRY_NEARBY_STEPS_DEG: [f64; 4] = [0.02, 0.05, 0.1, 0.2];

/// The apps' map of a country with an area table: shape -> area.
struct AreaMap {
    country: String,
    shape_property: String,
    shapes: Arc<Shapes>,
    /// Shape property value -> area ID.
    areas: HashMap<String, String>,
}

pub struct Maps {
    countries: Vec<CountryMap>,
    areas: Vec<AreaMap>,
    world: Shapes,
    pub methods: crate::calc::MethodsDoc,
}

/// A location's country, from the world map.
pub struct WorldCountry {
    pub code: String,
    pub name: String,
}

/// About 1, 2 and 4 km, in eight directions (the same as the app).
const NEARBY_STEPS_DEG: [f64; 3] = [0.01, 0.02, 0.04];
const DIRECTIONS: [(f64, f64); 8] = [
    (1.0, 0.0),
    (-1.0, 0.0),
    (0.0, 1.0),
    (0.0, -1.0),
    (1.0, 1.0),
    (1.0, -1.0),
    (-1.0, 1.0),
    (-1.0, -1.0),
];

/// The zone found for a location.
pub struct Located {
    pub country: String,
    pub zone: String,
    pub state: String,
    /// The district the point is in (the map's shapeName).
    pub district: Option<String>,
}

/// What v3 finds for a location.
pub enum LocatedArea {
    /// An area ID from the country's area table.
    Area(String),
    /// Elsewhere the zone is the area.
    Zone(Located),
}

/// The exact point first, then the nearest places within about 4 km.
fn at_or_near<T>(lat: f64, lng: f64, find: impl Fn(f64, f64) -> Option<T>) -> Option<T> {
    find(lat, lng).or_else(|| {
        NEARBY_STEPS_DEG.iter().find_map(|step| {
            DIRECTIONS
                .iter()
                .find_map(|(d_lat, d_lng)| find(lat + d_lat * step, lng + d_lng * step))
        })
    })
}

impl Maps {
    /// The area for the point, if it's in an official zone: like `locate`,
    /// but on the apps' map for countries with an area table.
    pub fn locate_area(&self, lat: f64, lng: f64, date: NaiveDate) -> Option<LocatedArea> {
        at_or_near(lat, lng, |lat, lng| {
            for map in &self.areas {
                if let Some(shape) = map.shapes.find(lng, lat) {
                    let id = map.areas.get(shape.property(&map.shape_property)?)?;
                    return Some(LocatedArea::Area(id.clone()));
                }
            }
            let located = self.locate_exact(lat, lng, Some(date))?;
            // A country with areas never answers with a zone.
            if self.areas.iter().any(|m| m.country == located.country) {
                return None;
            }
            Some(LocatedArea::Zone(located))
        })
    }

    /// The official zone for the point, if any. On a beach, a pier or a
    /// stilt village the point can sit just outside the district maps
    /// (Kukup, Pulau Perhentian), so like the app, take the nearest district
    /// within about 4 km.
    ///
    /// The zone is the one in force on `date` (countries whose map changes on
    /// a date, like Selangor's districts from 2027); without a date, today in
    /// the country.
    pub fn locate(&self, lat: f64, lng: f64, date: Option<NaiveDate>) -> Option<Located> {
        at_or_near(lat, lng, |lat, lng| self.locate_exact(lat, lng, date))
    }

    /// The country of a point (ISO 3166-1 alpha-2 and name), or None at sea.
    pub fn country(&self, lat: f64, lng: f64) -> Option<WorldCountry> {
        let at = |lat: f64, lng: f64| {
            let shape = self.world.find(lng, lat)?;
            Some(WorldCountry {
                code: shape.property("ISO_A2").filter(|c| c.len() == 2)?.to_string(),
                name: shape.property("NAME").unwrap_or_default().to_string(),
            })
        };
        at(lat, lng).or_else(|| {
            COUNTRY_NEARBY_STEPS_DEG.iter().find_map(|step| {
                DIRECTIONS
                    .iter()
                    .find_map(|(d_lat, d_lng)| at(lat + d_lat * step, lng + d_lng * step))
            })
        })
    }

    /// The official zone whose district contains the point exactly.
    fn locate_exact(&self, lat: f64, lng: f64, date: Option<NaiveDate>) -> Option<Located> {
        self.countries.iter().find_map(|c| {
            let date = date.unwrap_or_else(|| Utc::now().with_timezone(&c.tz).date_naive());
            let version = c.version(date);
            let shape = version.shapes.find(lng, lat)?;
            let entry = version.mapping.get(shape.property(&c.shape_property)?)?;
            Some(Located {
                country: c.code.clone(),
                zone: entry.zone.clone(),
                state: entry.state.clone(),
                district: shape.property("shapeName").map(str::to_string),
            })
        })
    }
}

type MonthKey = (String, String, i32, u32);
type Month = Arc<Vec<PrayerTimeRecord>>;

/// Found months live for `found`, 404s (cached as empty) for `missing`.
struct MonthExpiry {
    found: Duration,
    missing: Duration,
}

impl Expiry<MonthKey, Month> for MonthExpiry {
    fn expire_after_create(&self, _key: &MonthKey, value: &Month, _now: Instant) -> Option<Duration> {
        Some(if value.is_empty() { self.missing } else { self.found })
    }
}

pub struct DataStore {
    client: reqwest::Client,
    base_url: String,
    index: Cache<(), Arc<Index>>,
    last_index: RwLock<Option<Arc<Index>>>,
    maps: Cache<(), Arc<Maps>>,
    last_maps: RwLock<Option<Arc<Maps>>>,
    months: Cache<MonthKey, Month>,
    stale_months: Cache<MonthKey, Month>,
    /// The data version the caches were last brought up to.
    version: Mutex<Option<DataVersion>>,
}

impl DataStore {
    pub fn new(
        base_url: impl Into<String>,
        index_ttl: Duration,
        month_ttl: Duration,
        missing_ttl: Duration,
    ) -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .expect("failed to build HTTP client");

        Self {
            client,
            base_url: base_url.into().trim_end_matches('/').to_string(),
            index: Cache::builder().max_capacity(1).time_to_live(index_ttl).build(),
            last_index: RwLock::new(None),
            maps: Cache::builder().max_capacity(1).time_to_live(index_ttl).build(),
            last_maps: RwLock::new(None),
            months: Cache::builder()
                .max_capacity(MONTH_CACHE_CAPACITY)
                .expire_after(MonthExpiry {
                    found: month_ttl,
                    missing: missing_ttl,
                })
                .build(),
            stale_months: Cache::builder()
                .max_capacity(MONTH_CACHE_CAPACITY)
                .time_to_live(STALE_RETENTION)
                .build(),
            version: Mutex::new(None),
        }
    }

    /// Loads the zone index and maps (and notes the data version) so the first
    /// request doesn't wait for them, trying until it works.
    pub async fn warm_up(&self) {
        while let Err(e) = self.load_all().await {
            tracing::warn!("loading the zones and maps failed, trying again in 10s: {}", e);
            tokio::time::sleep(Duration::from_secs(10)).await;
        }
    }

    async fn load_all(&self) -> Result<(), Arc<Error>> {
        // The version first: if the data changes while the lists load, the
        // next check sees a newer version and refreshes them.
        {
            let mut version = self.version.lock().await;
            if version.is_none() {
                *version = data_repo::fetch_version(&self.client, &self.base_url).await.ok();
            }
        }
        self.index().await?;
        self.maps().await?;
        Ok(())
    }

    /// Whether the zones and maps are loaded, so requests can be answered.
    pub async fn is_ready(&self) -> bool {
        self.last_maps.read().await.is_some()
    }

    /// Checks the data version every `interval`, forever.
    pub async fn watch_version(&self, interval: Duration) {
        let mut ticks = tokio::time::interval(interval);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticks.tick().await;
            if let Err(e) = self.refresh_if_changed().await {
                tracing::warn!("data version check failed, trying again in {}s: {}", interval.as_secs(), e);
            }
        }
    }

    /// Refreshes the caches whose data changed since the last check. On an
    /// error nothing is dropped, and the next check tries again.
    pub async fn refresh_if_changed(&self) -> Result<(), Error> {
        let latest = data_repo::fetch_version(&self.client, &self.base_url).await?;
        let mut version = self.version.lock().await;
        if version.as_ref() == Some(&latest) {
            // Still current: renew them, so no request waits for a reload
            // when their cache time runs out.
            if let Some(index) = self.last_index.read().await.clone() {
                self.index.insert((), index).await;
            }
            if let Some(maps) = self.last_maps.read().await.clone() {
                self.maps.insert((), maps).await;
            }
            return Ok(());
        }
        let lists_changed = version.as_ref().is_none_or(|v| v.lists != latest.lists);
        let times_changed = version.as_ref().is_none_or(|v| v.times != latest.times);

        // Times first: a new zone list may name zones whose months were
        // cached as not published yet.
        if times_changed {
            self.months.invalidate_all();
        }
        // Load the new lists and maps before replacing the old ones, so
        // requests never wait for them. Maps only if a lookup has used them.
        if lists_changed {
            let index = self.load_index().await?;
            self.index.insert((), index.clone()).await;
            *self.last_index.write().await = Some(index);
            if self.last_maps.read().await.is_some() {
                let maps = self.load_maps().await?;
                self.maps.insert((), maps.clone()).await;
                *self.last_maps.write().await = Some(maps);
            }
        }
        tracing::info!(
            "data version {}/{} (lists refreshed: {}, times refreshed: {})",
            latest.lists, latest.times, lists_changed, times_changed
        );
        *version = Some(latest);
        Ok(())
    }

    /// The zone index, loading it if it isn't cached. If loading fails but an
    /// earlier load succeeded, returns that one.
    pub async fn index(&self) -> Result<Arc<Index>, Arc<Error>> {
        match self.index.try_get_with((), self.load_index()).await {
            Ok(index) => {
                *self.last_index.write().await = Some(index.clone());
                Ok(index)
            }
            Err(e) => match self.last_index.read().await.clone() {
                Some(stale) => {
                    tracing::warn!("failed to reload zone index, serving the previous one: {}", e);
                    Ok(stale)
                }
                None => Err(e),
            },
        }
    }

    async fn load_index(&self) -> Result<Arc<Index>, Error> {
        let countries = data_repo::fetch_countries(&self.client, &self.base_url).await?;

        // Owned inputs: borrowing closures here make the handler futures !Send.
        let codes: Vec<String> = countries.iter().map(|c| c.code.clone()).collect();
        let lists: Vec<Result<(Vec<Zone>, Vec<Area>), Error>> = stream::iter(codes)
            .map(|code| {
                let client = self.client.clone();
                let base_url = self.base_url.clone();
                async move {
                    futures::try_join!(
                        data_repo::fetch_zones(&client, &base_url, &code),
                        data_repo::fetch_areas(&client, &base_url, &code),
                    )
                }
            })
            .buffered(ZONE_FETCH_CONCURRENCY)
            .collect()
            .await;
        let (mut zones, mut areas) = (Vec::new(), Vec::new());
        for list in lists {
            let (z, a) = list?;
            zones.extend(z);
            areas.extend(a);
        }
        // Never cache an empty index: every zone lookup would 404 for a day.
        if zones.is_empty() {
            return Err("data source returned no zones".into());
        }

        tracing::info!(
            "loaded {} countries, {} zones, {} areas",
            countries.len(),
            zones.len(),
            areas.len()
        );
        Ok(Arc::new(Index::new(countries, zones).with_areas(areas)))
    }

    /// The maps for finding a location's zone, loading them if they aren't
    /// cached. If loading fails but an earlier load succeeded, returns that one.
    pub async fn maps(&self) -> Result<Arc<Maps>, Arc<Error>> {
        match self.maps.try_get_with((), self.load_maps()).await {
            Ok(maps) => {
                *self.last_maps.write().await = Some(maps.clone());
                Ok(maps)
            }
            Err(e) => match self.last_maps.read().await.clone() {
                Some(stale) => {
                    tracing::warn!("failed to reload maps, serving the previous ones: {}", e);
                    Ok(stale)
                }
                None => Err(e),
            },
        }
    }

    async fn load_maps(&self) -> Result<Arc<Maps>, Error> {
        let index = self.index().await.map_err(|e| e.to_string())?;
        let countries: Vec<Country> = index.countries.clone();
        let loaded: Vec<Result<(CountryMap, Option<AreaMap>), Error>> = stream::iter(countries)
            .map(|country| {
                let client = self.client.clone();
                let tz = index
                    .zones
                    .iter()
                    .find(|z| z.country == country.code)
                    .map(|z| z.tz())
                    .unwrap_or(chrono_tz::UTC);
                let areas: HashMap<String, String> = index
                    .areas
                    .values()
                    .filter(|a| a.country == country.code)
                    .map(|a| (a.shape.clone(), a.id.clone()))
                    .collect();
                async move {
                    let dated: Vec<(Option<NaiveDate>, String, String)> = if country.maps.is_empty() {
                        vec![(None, country.geojson.clone(), country.mapping.clone())]
                    } else {
                        let mut maps = country.maps.clone();
                        maps.sort_by_key(|m| m.from);
                        maps.into_iter().map(|m| (Some(m.from), m.geojson, m.mapping)).collect()
                    };
                    let mut shapes_by_url: HashMap<String, Arc<Shapes>> = HashMap::new();
                    let mut versions = Vec::new();
                    for (from, geojson_url, mapping_url) in dated {
                        let shapes = match shapes_by_url.get(&geojson_url) {
                            Some(shapes) => shapes.clone(),
                            None => {
                                let geojson = data_repo::fetch_geojson(&client, &geojson_url).await?;
                                let shapes = Arc::new(Shapes::from_geojson(geojson));
                                shapes_by_url.insert(geojson_url, shapes.clone());
                                shapes
                            }
                        };
                        let mapping = data_repo::fetch_mapping(&client, &mapping_url).await?;
                        versions.push(MapVersion { from, shapes, mapping });
                    }
                    let area_map = if areas.is_empty() {
                        None
                    } else {
                        let shapes = match shapes_by_url.get(&country.geojson) {
                            Some(shapes) => shapes.clone(),
                            None => Arc::new(Shapes::from_geojson(
                                data_repo::fetch_geojson(&client, &country.geojson).await?,
                            )),
                        };
                        Some(AreaMap {
                            country: country.code.clone(),
                            shape_property: country.shape_property.clone(),
                            shapes,
                            areas,
                        })
                    };
                    let map = CountryMap {
                        code: country.code,
                        shape_property: country.shape_property,
                        tz,
                        versions,
                    };
                    Ok((map, area_map))
                }
            })
            .buffered(ZONE_FETCH_CONCURRENCY)
            .collect()
            .await;
        let (countries, areas): (Vec<_>, Vec<_>) =
            loaded.into_iter().collect::<Result<Vec<_>, _>>()?.into_iter().unzip();
        let areas: Vec<AreaMap> = areas.into_iter().flatten().collect();
        tracing::info!(
            "loaded maps for {} countries, {} districts",
            countries.len(),
            countries.iter().map(|c| c.version(NaiveDate::MAX).shapes.len()).sum::<usize>()
        );
        let world_url = format!("{}/{}", self.base_url, WORLD_MAP);
        let (world, methods) = futures::try_join!(
            data_repo::fetch_geojson(&self.client, &world_url),
            data_repo::fetch_methods(&self.client, &self.base_url),
        )?;
        let world = Shapes::from_geojson(world);
        tracing::info!("loaded the world map, {} countries, and {} methods", world.len(), methods.methods.len());
        Ok(Arc::new(Maps { countries, areas, world, methods }))
    }

    async fn month(&self, zone: &Zone, year: i32, month: u32) -> Result<Month, Arc<Error>> {
        let code = zone.files_for(year, month);
        let key = (zone.country.clone(), code.to_string(), year, month);
        let fetched = self
            .months
            .try_get_with(key.clone(), async {
                let month: Month = Arc::new(
                    data_repo::fetch_prayer_times(
                        &self.client,
                        &self.base_url,
                        &zone.country,
                        code,
                        year,
                        month,
                    )
                    .await?,
                );
                self.stale_months.insert(key.clone(), month.clone()).await;
                Ok(month)
            })
            .await;

        match fetched {
            Ok(month) => Ok(month),
            Err(e) => match self.stale_months.get(&key).await {
                Some(stale) => {
                    tracing::warn!(
                        "failed to fetch {}/{} {}-{:02}, serving the previous copy: {}",
                        zone.country, code, year, month, e
                    );
                    Ok(stale)
                }
                None => Err(e),
            },
        }
    }

    /// Prayer times for `zone` from `from` to `to` inclusive, sorted by date.
    /// Months not published yet are skipped, like dates missing from the DB were.
    pub async fn prayer_times(
        &self,
        zone: &Zone,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Result<Vec<PrayerTimeRecord>, Arc<Error>> {
        // All months at once: at most ~26 (the 750-day limit), and it keeps a
        // cold request to about one CDN round trip.
        let months: Vec<Month> = future::try_join_all(
            months_between(from, to)
                .into_iter()
                // Nobody publishes times for these years: don't ask the CDN.
                .filter(|(year, _)| (FIRST_YEAR..=Utc::now().year() + 2).contains(year))
                .map(|(year, month)| self.month(zone, year, month)),
        )
        .await?;

        let mut records: Vec<PrayerTimeRecord> = months
            .iter()
            .flat_map(|m| m.iter())
            .filter(|r| r.date >= from && r.date <= to)
            .cloned()
            .collect();
        // Stable sort, then keep the first record per date: the DB version
        // inserted with ON CONFLICT DO NOTHING.
        records.sort_by_key(|r| r.date);
        records.dedup_by_key(|r| r.date);
        Ok(records)
    }
}

/// (year, month) for every month touched by `from..=to`.
fn months_between(from: NaiveDate, to: NaiveDate) -> Vec<(i32, u32)> {
    let mut months = Vec::new();
    let (mut year, mut month) = (from.year(), from.month());
    while (year, month) <= (to.year(), to.month()) {
        months.push((year, month));
        if month == 12 {
            year += 1;
            month = 1;
        } else {
            month += 1;
        }
    }
    months
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use axum::{Router, extract::State, http::{StatusCode, Uri}};

    /// A fake CDN: one country (XX), one zone (XX01), one month (2026-01).
    #[derive(Default)]
    struct MockCdn {
        fail: AtomicBool,
        /// Only the zone list fails.
        fail_zones: AtomicBool,
        /// Bumped by the tests to publish new lists or times.
        lists: AtomicUsize,
        times: AtomicUsize,
        hits: AtomicUsize,
    }

    async fn serve(State(cdn): State<Arc<MockCdn>>, uri: Uri) -> (StatusCode, String) {
        cdn.hits.fetch_add(1, Ordering::SeqCst);
        if cdn.fail.load(Ordering::SeqCst) {
            return (StatusCode::INTERNAL_SERVER_ERROR, String::new());
        }
        let (lists, times) = (cdn.lists.load(Ordering::SeqCst), cdn.times.load(Ordering::SeqCst));
        if uri.path() == "/version.json" {
            return (StatusCode::OK, format!(r#"{{"lists": "{lists}", "times": "{times}"}}"#));
        }
        if uri.path() == "/zones/XX.yaml" && cdn.fail_zones.load(Ordering::SeqCst) {
            return (StatusCode::INTERNAL_SERVER_ERROR, String::new());
        }
        let body = match uri.path() {
            // The second list renames the zone; the second times move Maghrib.
            "/zones/XX.yaml" if lists == 1 => "zones:\n  - {code: XX01, country: XX, state: S, location: New, timezone: Asia/Kuala_Lumpur}\n",
            "/prayer-times/XX/XX01/2026-01.json" if times == 1 => r#"[{"date": "2026-01-01", "imsak": "05:50", "fajr": "06:00", "syuruk": "07:10", "dhuhr": "13:15", "asr": "16:40", "maghrib": "19:20", "isha": "20:30"}]"#,
            "/countries.yaml" => "countries:\n  - {code: XX, name: X, source: X, geojson: g, mapping: m, shape_property: p}\n",
            "/zones/XX.yaml" => "zones:\n  - {code: XX01, country: XX, state: S, location: L, timezone: Asia/Kuala_Lumpur}\n",
            "/prayer-times/XX/XX01/2026-01.json" => r#"[{"date": "2026-01-01", "imsak": "05:50", "fajr": "06:00", "syuruk": "07:10", "dhuhr": "13:15", "asr": "16:40", "maghrib": "19:15", "isha": "20:30"}]"#,
            _ => return (StatusCode::NOT_FOUND, String::new()),
        };
        (StatusCode::OK, body.to_string())
    }

    async fn mock_cdn() -> (Arc<MockCdn>, String) {
        let cdn = Arc::new(MockCdn::default());
        let app = Router::new().fallback(serve).with_state(cdn.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (cdn, url)
    }

    const TTL: Duration = Duration::from_millis(300);
    const LONG: Duration = Duration::from_secs(3600);

    async fn zone(store: &DataStore) -> Zone {
        store.index().await.unwrap().zone("XX01").unwrap().clone()
    }

    #[tokio::test]
    async fn test_found_month_is_fetched_once() {
        let (cdn, url) = mock_cdn().await;
        let store = DataStore::new(url, LONG, LONG, LONG);
        let z = zone(&store).await;
        let before = cdn.hits.load(Ordering::SeqCst);

        for _ in 0..3 {
            let records = store.prayer_times(&z, date(2026, 1, 1), date(2026, 1, 31)).await.unwrap();
            assert_eq!(records.len(), 1);
        }
        assert_eq!(cdn.hits.load(Ordering::SeqCst) - before, 1);
    }

    #[tokio::test]
    async fn test_missing_month_expires_on_missing_ttl() {
        let (cdn, url) = mock_cdn().await;
        let store = DataStore::new(url, LONG, LONG, TTL);
        let z = zone(&store).await;
        let before = cdn.hits.load(Ordering::SeqCst);

        let feb = || store.prayer_times(&z, date(2026, 2, 1), date(2026, 2, 28));
        assert!(feb().await.unwrap().is_empty());
        assert!(feb().await.unwrap().is_empty());
        assert_eq!(cdn.hits.load(Ordering::SeqCst) - before, 1, "404 is cached");

        tokio::time::sleep(TTL * 2).await;
        assert!(feb().await.unwrap().is_empty());
        assert_eq!(cdn.hits.load(Ordering::SeqCst) - before, 2, "404 refetched after missing TTL");
    }

    #[tokio::test]
    async fn test_failed_refetch_serves_stale_month() {
        let (cdn, url) = mock_cdn().await;
        let store = DataStore::new(url, LONG, TTL, TTL);
        let z = zone(&store).await;
        let jan = || store.prayer_times(&z, date(2026, 1, 1), date(2026, 1, 31));
        assert_eq!(jan().await.unwrap().len(), 1);

        cdn.fail.store(true, Ordering::SeqCst);
        tokio::time::sleep(TTL * 2).await;
        let before = cdn.hits.load(Ordering::SeqCst);
        assert_eq!(jan().await.unwrap().len(), 1, "stale copy served");
        assert!(cdn.hits.load(Ordering::SeqCst) > before, "refetch was attempted");
    }

    #[tokio::test]
    async fn test_failed_fetch_without_stale_copy_errors() {
        let (cdn, url) = mock_cdn().await;
        let store = DataStore::new(url, LONG, LONG, LONG);
        let z = zone(&store).await;

        cdn.fail.store(true, Ordering::SeqCst);
        assert!(store.prayer_times(&z, date(2026, 1, 1), date(2026, 1, 31)).await.is_err());
        // Errors aren't cached: once the CDN recovers, the next request works.
        cdn.fail.store(false, Ordering::SeqCst);
        assert_eq!(store.prayer_times(&z, date(2026, 1, 1), date(2026, 1, 31)).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn test_failed_index_reload_serves_stale_index() {
        let (cdn, url) = mock_cdn().await;
        let store = DataStore::new(url, TTL, LONG, LONG);
        assert!(store.index().await.unwrap().zone("XX01").is_some());

        cdn.fail.store(true, Ordering::SeqCst);
        tokio::time::sleep(TTL * 2).await;
        assert!(store.index().await.unwrap().zone("XX01").is_some());
    }

    #[tokio::test]
    async fn test_index_load_failure_without_stale_copy_errors() {
        let (cdn, url) = mock_cdn().await;
        cdn.fail.store(true, Ordering::SeqCst);
        let store = DataStore::new(url, LONG, LONG, LONG);
        assert!(store.index().await.is_err());
    }

    async fn maghrib(store: &DataStore, z: &Zone) -> String {
        let records = store.prayer_times(z, date(2026, 1, 1), date(2026, 1, 31)).await.unwrap();
        records[0].maghrib.format("%H:%M").to_string()
    }

    #[tokio::test]
    async fn test_unchanged_version_renews_the_index() {
        let (cdn, url) = mock_cdn().await;
        let store = DataStore::new(url, Duration::from_millis(600), LONG, LONG);
        store.refresh_if_changed().await.unwrap();
        tokio::time::sleep(Duration::from_millis(400)).await;
        store.refresh_if_changed().await.unwrap();
        tokio::time::sleep(Duration::from_millis(400)).await;
        let hits = cdn.hits.load(Ordering::SeqCst);
        store.index().await.unwrap();
        assert_eq!(cdn.hits.load(Ordering::SeqCst), hits, "still cached");
    }

    #[tokio::test]
    async fn test_new_version_refreshes_only_what_changed() {
        let (cdn, url) = mock_cdn().await;
        let store = DataStore::new(url, LONG, LONG, LONG);
        store.refresh_if_changed().await.unwrap();
        let z = zone(&store).await;
        assert_eq!(maghrib(&store, &z).await, "19:15");

        // Unchanged: one request for the version, everything stays cached.
        let before = cdn.hits.load(Ordering::SeqCst);
        store.refresh_if_changed().await.unwrap();
        maghrib(&store, &z).await;
        assert_eq!(cdn.hits.load(Ordering::SeqCst) - before, 1);

        // New times: the month is fetched again, the lists aren't.
        cdn.times.store(1, Ordering::SeqCst);
        assert_eq!(maghrib(&store, &z).await, "19:15", "not checked yet");
        let before = cdn.hits.load(Ordering::SeqCst);
        store.refresh_if_changed().await.unwrap();
        assert_eq!(maghrib(&store, &z).await, "19:20");
        assert_eq!(zone(&store).await.location, "L");
        assert_eq!(cdn.hits.load(Ordering::SeqCst) - before, 2, "version and month");

        // New lists: the zone is fetched again, the month isn't.
        cdn.lists.store(1, Ordering::SeqCst);
        let before = cdn.hits.load(Ordering::SeqCst);
        store.refresh_if_changed().await.unwrap();
        assert_eq!(zone(&store).await.location, "New");
        maghrib(&store, &z).await;
        assert_eq!(cdn.hits.load(Ordering::SeqCst) - before, 4, "version, countries, zones and areas");
    }

    #[tokio::test]
    async fn test_failed_refresh_keeps_the_old_data_and_tries_again() {
        let (cdn, url) = mock_cdn().await;
        let store = DataStore::new(url, LONG, LONG, LONG);
        store.refresh_if_changed().await.unwrap();

        cdn.lists.store(1, Ordering::SeqCst);
        cdn.fail_zones.store(true, Ordering::SeqCst);
        assert!(store.refresh_if_changed().await.is_err());
        assert_eq!(zone(&store).await.location, "L");

        cdn.fail_zones.store(false, Ordering::SeqCst);
        store.refresh_if_changed().await.unwrap();
        assert_eq!(zone(&store).await.location, "New");
    }

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    /// A one-square district "Petaling" mapped to SGR01 until 2026 and to
    /// MFSGR03 from 2027-01-01, sharing one GeoJSON.
    fn dated_maps() -> Maps {
        let geojson: crate::geo::FeatureCollection = serde_json::from_str(
            r#"{"features": [{"properties": {"shapeName": "Petaling"},
                "geometry": {"type": "Polygon", "coordinates": [[[101,3],[102,3],[102,4],[101,4],[101,3]]]}}]}"#,
        )
        .unwrap();
        let shapes = Arc::new(Shapes::from_geojson(geojson));
        let mapping = |zone: &str| {
            HashMap::from([(
                "Petaling".to_string(),
                MappingEntry { zone: zone.into(), state: "Selangor".into() },
            )])
        };
        let world: crate::geo::FeatureCollection = serde_json::from_str(r#"{"features": []}"#).unwrap();
        Maps {
            countries: vec![CountryMap {
                code: "MY".into(),
                shape_property: "shapeName".into(),
                tz: chrono_tz::Asia::Kuala_Lumpur,
                versions: vec![
                    MapVersion { from: Some(date(2026, 1, 1)), shapes: shapes.clone(), mapping: mapping("SGR01") },
                    MapVersion { from: Some(date(2027, 1, 1)), shapes, mapping: mapping("MFSGR03") },
                ],
            }],
            areas: vec![],
            world: Shapes::from_geojson(world),
            methods: serde_yaml::from_str("default: X\nmethods: {}\ncountries: {}\n").unwrap(),
        }
    }

    #[test]
    fn test_zone_follows_the_map_in_force_on_the_date() {
        let maps = dated_maps();
        let zone = |d| maps.locate(3.5, 101.5, Some(d)).map(|l| l.zone);
        assert_eq!(zone(date(2026, 12, 31)).as_deref(), Some("SGR01"));
        assert_eq!(zone(date(2027, 1, 1)).as_deref(), Some("MFSGR03"));
        assert_eq!(zone(date(2030, 6, 1)).as_deref(), Some("MFSGR03"));
        // Before the first entry: the first map.
        assert_eq!(zone(date(2020, 1, 1)).as_deref(), Some("SGR01"));
        // No date: today in the country, which is one of the two.
        assert!(maps.locate(3.5, 101.5, None).is_some());
        assert!(maps.locate(10.0, 10.0, Some(date(2027, 1, 1))).is_none());
    }

    #[test]
    fn test_months_between_same_month() {
        assert_eq!(months_between(date(2026, 4, 1), date(2026, 4, 30)), vec![(2026, 4)]);
    }

    #[test]
    fn test_months_between_across_years() {
        assert_eq!(
            months_between(date(2026, 11, 15), date(2027, 2, 1)),
            vec![(2026, 11), (2026, 12), (2027, 1), (2027, 2)]
        );
    }

    #[test]
    fn test_months_between_empty_when_reversed() {
        assert!(months_between(date(2026, 5, 1), date(2026, 4, 1)).is_empty());
    }
}
