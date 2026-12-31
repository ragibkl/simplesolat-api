use std::collections::{BTreeMap, HashMap};

use chrono::{NaiveDate, NaiveTime};
use serde::{self, Deserialize, Deserializer, Serialize};

pub const DEFAULT_BASE_URL: &str = "https://simplesolat-data.netlify.app";

pub type Error = Box<dyn std::error::Error + Send + Sync>;

/// Deserialize HH:MM or HH:MM:SS time strings.
fn deserialize_time<'de, D>(deserializer: D) -> Result<NaiveTime, D::Error>
where
    D: Deserializer<'de>,
{
    let s = String::deserialize(deserializer)?;
    NaiveTime::parse_from_str(&s, "%H:%M")
        .or_else(|_| NaiveTime::parse_from_str(&s, "%H:%M:%S"))
        .map_err(serde::de::Error::custom)
}

/// Deserialize an optional HH:MM time (absent, null or a time string).
fn deserialize_opt_time<'de, D>(deserializer: D) -> Result<Option<NaiveTime>, D::Error>
where
    D: Deserializer<'de>,
{
    let s: Option<String> = Option::deserialize(deserializer)?;
    s.map(|s| {
        NaiveTime::parse_from_str(&s, "%H:%M")
            .or_else(|_| NaiveTime::parse_from_str(&s, "%H:%M:%S"))
            .map_err(serde::de::Error::custom)
    })
    .transpose()
}

/// Country definition from countries.yaml
#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct Country {
    pub code: String,
    pub name: String,
    pub source: String,
    pub geojson: String,
    pub mapping: String,
    pub shape_property: String,
    /// The map in force from each date (simplesolat-data `maps`). Empty:
    /// `geojson` + `mapping` apply on every date.
    #[serde(default)]
    pub maps: Vec<DatedMap>,
}

/// One entry of a country's `maps`: applies from `from` until the next one.
#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct DatedMap {
    pub from: NaiveDate,
    pub geojson: String,
    pub mapping: String,
}

#[derive(Debug, Deserialize)]
struct CountriesConfig {
    countries: Vec<Country>,
}

/// Zone definition from zones/{CC}.yaml
#[derive(Debug, Deserialize, Clone)]
pub struct Zone {
    pub code: String,
    pub country: String,
    pub state: String,
    pub location: String,
    pub timezone: String,
    /// The zone's own authority, when it differs from the country's (e.g.
    /// "Mufti Selangor" for MFSGR01-09); otherwise the country's applies.
    #[serde(default)]
    pub source: Option<String>,
    /// The zone's place name from a date, when the authority reuses the code
    /// for another area (JAKIM's SGR01-03 from 2027). `location` is the name
    /// before the first entry.
    #[serde(default)]
    pub renamed: Vec<Renamed>,
    /// Left out of zone lists, still served by code (Selangor's MFSGR01-09,
    /// which have the same times as JAKIM's SGR01-09 from 2027).
    #[serde(default)]
    pub hidden: bool,
    /// Where the zone's month files are from a date, when the authority reused
    /// the code but the files under it keep the old meaning (JAKIM's SWK01-09
    /// from 2027: apps holding an older map still read them).
    #[serde(default)]
    pub files: Vec<ZoneFiles>,
}

/// Whose month files hold a zone's times from a date (zones/{CC}.yaml `files`).
#[derive(Debug, Deserialize, Clone)]
pub struct ZoneFiles {
    /// The first of a month.
    pub from: NaiveDate,
    pub zone: String,
}

/// A zone's place name from a date (zones/{CC}.yaml `renamed`).
#[derive(Debug, Deserialize, Clone)]
pub struct Renamed {
    pub from: NaiveDate,
    pub location: String,
}

impl Zone {
    /// Returns the IANA timezone for this zone.
    pub fn tz(&self) -> chrono_tz::Tz {
        self.timezone.parse().unwrap_or(chrono_tz::Asia::Kuala_Lumpur)
    }

    /// The zone's place name on `date`.
    pub fn location_on(&self, date: NaiveDate) -> &str {
        self.renamed
            .iter()
            .filter(|r| r.from <= date)
            .max_by_key(|r| r.from)
            .map_or(self.location.as_str(), |r| r.location.as_str())
    }

    /// The zone code whose files have this zone's times for that month.
    pub fn files_for(&self, year: i32, month: u32) -> &str {
        let first = NaiveDate::from_ymd_opt(year, month, 1);
        self.files
            .iter()
            .filter(|f| first.is_some_and(|first| f.from <= first))
            .max_by_key(|f| f.from)
            .map_or(self.code.as_str(), |f| f.zone.as_str())
    }

    /// Today's date in the zone.
    pub fn today(&self) -> NaiveDate {
        chrono::Utc::now().with_timezone(&self.tz()).date_naive()
    }

    /// The zone's place name today.
    pub fn location_today(&self) -> &str {
        self.location_on(self.today())
    }
}

#[derive(Debug, Deserialize)]
struct ZonesConfig {
    zones: Vec<Zone>,
}

/// An area from areas/{CC}.yaml: one shape of the apps' map, with a permanent
/// ID. Its month files are prayer-times/{CC}/{id}/{YYYY-MM}.json.
#[derive(Debug, Deserialize, Clone)]
pub struct Area {
    pub id: String,
    pub name: String,
    pub state: String,
    /// The map's shape property value.
    pub shape: String,
    /// The zone whose timetable it follows, by the date it starts.
    pub zones: BTreeMap<NaiveDate, String>,
    /// Filled in after loading: the file's country.
    #[serde(default)]
    pub country: String,
}

impl Area {
    /// The zone followed on `date` (the first one for earlier dates).
    pub fn zone_on(&self, date: NaiveDate) -> Option<&str> {
        self.zones
            .range(..=date)
            .next_back()
            .or_else(|| self.zones.first_key_value())
            .map(|(_, zone)| zone.as_str())
    }
}

#[derive(Debug, Deserialize)]
struct AreasConfig {
    areas: Vec<Area>,
}

/// Prayer time record from prayer-times/{CC}/{zone}/{year}-{month}.json
#[derive(Debug, Deserialize, Clone)]
pub struct PrayerTimeRecord {
    pub date: NaiveDate,
    #[serde(deserialize_with = "deserialize_time")]
    pub imsak: NaiveTime,
    #[serde(deserialize_with = "deserialize_time")]
    pub fajr: NaiveTime,
    #[serde(deserialize_with = "deserialize_time")]
    pub syuruk: NaiveTime,
    /// Only where the authority publishes it (JAKIM, KHEU, Kemenag).
    #[serde(default, deserialize_with = "deserialize_opt_time")]
    pub dhuha: Option<NaiveTime>,
    #[serde(deserialize_with = "deserialize_time")]
    pub dhuhr: NaiveTime,
    #[serde(deserialize_with = "deserialize_time")]
    pub asr: NaiveTime,
    #[serde(deserialize_with = "deserialize_time")]
    pub maghrib: NaiveTime,
    #[serde(deserialize_with = "deserialize_time")]
    pub isha: NaiveTime,
    /// From a stand-in source until the authority publishes (Sabah's
    /// poster-based months); replaced later.
    #[serde(default)]
    pub provisional: bool,
}

/// version.json: a fingerprint of the published data. Each part changes only
/// when its files do.
#[derive(Debug, Deserialize, Clone, PartialEq, Eq)]
pub struct DataVersion {
    /// Countries, zones, areas, methods, maps and mappings.
    pub lists: String,
    /// Prayer times.
    pub times: String,
}

/// Fetches version.json from the data repo.
pub async fn fetch_version(client: &reqwest::Client, base_url: &str) -> Result<DataVersion, Error> {
    let url = format!("{}/version.json", base_url);
    Ok(client.get(&url).send().await?.error_for_status()?.json().await?)
}

/// Fetches countries.yaml from the data repo.
pub async fn fetch_countries(
    client: &reqwest::Client,
    base_url: &str,
) -> Result<Vec<Country>, Error> {
    let url = format!("{}/countries.yaml", base_url);
    let text = client
        .get(&url)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    let config: CountriesConfig = serde_yaml::from_str(&text)?;
    Ok(config.countries)
}

/// Fetches zones/{CC}.yaml from the data repo.
pub async fn fetch_zones(
    client: &reqwest::Client,
    base_url: &str,
    country_code: &str,
) -> Result<Vec<Zone>, Error> {
    let url = format!("{}/zones/{}.yaml", base_url, country_code);
    let response = client.get(&url).send().await?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(Vec::new());
    }
    let text = response.error_for_status()?.text().await?;
    let config: ZonesConfig = serde_yaml::from_str(&text)?;
    Ok(config.zones)
}

/// Fetches areas/{CC}.yaml from the data repo. Empty on 404: most countries
/// have no area table, and their zone codes serve as area IDs.
pub async fn fetch_areas(
    client: &reqwest::Client,
    base_url: &str,
    country_code: &str,
) -> Result<Vec<Area>, Error> {
    let url = format!("{}/areas/{}.yaml", base_url, country_code);
    let response = client.get(&url).send().await?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(Vec::new());
    }
    let text = response.error_for_status()?.text().await?;
    let mut config: AreasConfig = serde_yaml::from_str(&text)?;
    for area in &mut config.areas {
        area.country = country_code.to_string();
    }
    Ok(config.areas)
}

/// Fetches prayer-times/{CC}/{zone}/{year}-{month}.json from the data repo.
/// Returns empty vec on 404 (data not available yet).
pub async fn fetch_prayer_times(
    client: &reqwest::Client,
    base_url: &str,
    country_code: &str,
    zone_code: &str,
    year: i32,
    month: u32,
) -> Result<Vec<PrayerTimeRecord>, Error> {
    let url = format!(
        "{}/prayer-times/{}/{}/{}-{:02}.json",
        base_url, country_code, zone_code, year, month
    );
    let response = client.get(&url).send().await?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(Vec::new());
    }
    let records: Vec<PrayerTimeRecord> = response.error_for_status()?.json().await?;
    Ok(records)
}

/// One entry of mappings/{CC}-*.json: a district's zone.
#[derive(Debug, Deserialize, Clone)]
pub struct MappingEntry {
    pub zone: String,
    pub state: String,
}

/// Fetches a country's GeoJSON map (the URL from countries.yaml).
pub async fn fetch_geojson(
    client: &reqwest::Client,
    url: &str,
) -> Result<crate::geo::FeatureCollection, Error> {
    let bytes = client.get(url).send().await?.error_for_status()?.bytes().await?;
    Ok(serde_json::from_slice(&bytes)?)
}

/// Fetches methods.yaml: the calculation method of each country.
pub async fn fetch_methods(
    client: &reqwest::Client,
    base_url: &str,
) -> Result<crate::calc::MethodsDoc, Error> {
    let text = client
        .get(format!("{base_url}/methods.yaml"))
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    Ok(serde_yaml::from_str(&text)?)
}

/// Fetches a country's mapping from district (shape property) to zone.
pub async fn fetch_mapping(
    client: &reqwest::Client,
    url: &str,
) -> Result<HashMap<String, MappingEntry>, Error> {
    let mapping = client.get(url).send().await?.error_for_status()?.json().await?;
    Ok(mapping)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE_URL: &str = DEFAULT_BASE_URL;

    fn client() -> reqwest::Client {
        reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .unwrap()
    }

    #[tokio::test]
    async fn test_fetch_countries() {
        let countries = fetch_countries(&client(), BASE_URL).await.unwrap();
        assert!(countries.len() >= 5);
        let my = countries.iter().find(|c| c.code == "MY").unwrap();
        assert_eq!(my.name, "Malaysia");
        assert!(my.geojson.contains("MY"));
    }

    #[tokio::test]
    async fn test_fetch_zones() {
        let zones = fetch_zones(&client(), BASE_URL, "MY").await.unwrap();
        assert!(zones.len() >= 59);
        let sgr01 = zones.iter().find(|z| z.code == "SGR01").unwrap();
        assert_eq!(sgr01.timezone, "Asia/Kuala_Lumpur");
    }

    #[tokio::test]
    async fn test_fetch_prayer_times() {
        let records = fetch_prayer_times(&client(), BASE_URL, "MY", "SGR01", 2026, 4)
            .await
            .unwrap();
        assert_eq!(records.len(), 30); // April has 30 days
        assert_eq!(records[0].date, NaiveDate::from_ymd_opt(2026, 4, 1).unwrap());
        assert!(records[0].fajr < records[0].syuruk);
        assert!(records[0].dhuhr < records[0].asr);
    }

    #[tokio::test]
    async fn test_fetch_prayer_times_404() {
        let records = fetch_prayer_times(&client(), BASE_URL, "MY", "SGR01", 2099, 1)
            .await
            .unwrap();
        assert!(records.is_empty());
    }

    #[tokio::test]
    async fn test_fetch_zones_unknown_country() {
        let zones = fetch_zones(&client(), BASE_URL, "XX").await.unwrap();
        assert!(zones.is_empty());
    }
}

#[cfg(test)]
mod renamed_tests {
    use super::*;

    #[test]
    fn test_location_follows_the_date() {
        let zone: Zone = serde_yaml::from_str(
            "code: SGR03\ncountry: MY\nstate: Selangor\nlocation: Klang, Kuala Langat\n\
             timezone: Asia/Kuala_Lumpur\nrenamed:\n  - from: \"2027-01-01\"\n    location: Petaling\n",
        )
        .unwrap();
        let d = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        assert_eq!(zone.location_on(d("2026-12-31")), "Klang, Kuala Langat");
        assert_eq!(zone.location_on(d("2027-01-01")), "Petaling");
        assert_eq!(zone.location_on(d("2030-06-01")), "Petaling");
    }
}
