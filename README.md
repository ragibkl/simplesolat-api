# Simplesolat API

> Free REST API for official prayer times, served from the open [simplesolat-data](https://github.com/ragibkl/simplesolat-data) dataset

**Live API:** https://api.simplesolat.com

Send a location and a date, get that day's prayer times. Inside an official
zone they come straight from the country's religious authority; anywhere else
in the world they're calculated with the country's usual method, and the
response says which. Times are local (`"HH:MM"`, in the place's timezone). No
key, no sign-up. Use it, or run your own copy (below): it's MIT licensed and
has no database.

## Using it in your app

Yes, you can. There's no need to ask.

- **Use it freely** in your app, website or project: free, no key, no sign-up,
  commercial or not.
- **Or take a copy:** run your own copy of this API (below), use the same data
  as static files on the CDN ([simplesolat-data](https://github.com/ragibkl/simplesolat-data),
  `https://simplesolat-data.netlify.app`), or fork the
  [simplesolat app](https://github.com/ragibkl/simplesolat). It's all open
  source.
- **Credit the authority:** the times belong to the authority in each
  response's `authority` field (JAKIM, MUIS, KHEU, Kemenag, Diyanet and
  others), so name it where you show them. A mention of simplesolat is
  welcome but optional.
- **Best effort:** the API is run by one person, with no uptime guarantee. For heavy traffic or lower
  latency, use the CDN files or run your own copy. We try hard not to make
  breaking changes.
- **Cache on the device:** fetch a month and keep it.
- **Found a new official source, or a mismatch?** Please
  [open an issue](https://github.com/ragibkl/simplesolat-data/issues).

---

## Quick start

```bash
curl -X POST https://api.simplesolat.com/v3/prayer-times/by-location \
  -H "Content-Type: application/json" \
  -d '{"lat": 3.139, "lng": 101.687, "date": "2027-01-15"}'
```

```json
{
  "source": "official",
  "country": {"code": "MY", "name": "Malaysia"},
  "area": {"id": "MY-WLY-KUALA-LUMPUR", "name": "Kuala Lumpur", "state": "W.P. Kuala Lumpur"},
  "authority": "JAKIM",
  "method": null,
  "timezone": "Asia/Kuala_Lumpur",
  "check_again_after": "2027-01-05",
  "days": [
    {"date": "2027-01-15", "utc_offset": "+08:00", "imsak": "06:01", "fajr": "06:11",
     "syuruk": "07:23", "dhuha": "07:48", "dhuhr": "13:25", "asr": "16:48",
     "maghrib": "19:23", "isha": "20:36", "provisional": false}
  ]
}
```

Use `"month": "YYYY-MM"` instead of `date` for a whole month. That's usually
all an app needs: the place, whose times they are and the times themselves come
from one call, so they always match. More in [API v3](#api-v3).

**Already on v2?** It stays, and you don't have to move. See
[Moving from v2](#moving-from-v2).

### 2027: Selangor

From 1 January 2027 Selangor's prayer times follow its 9 districts. JAKIM
publishes them as `SGR01`–`SGR09`: Hulu Selangor, Gombak, Petaling, Hulu
Langat, Sepang, Sabak Bernam, Kuala Selangor, Klang, Kuala Langat (the same
times as Jabatan Mufti Negeri Selangor's district tables). For 2027 dates the
API answers with these; 2026 dates still get the three old zones.

**JAKIM reused `SGR01`–`SGR03`:** until 31 December 2026 they're the old three
zones, from 1 January single districts (`SGR02` was Kuala Selangor and Sabak
Bernam; in 2027 it's Gombak). If your app stores a zone code, look it up again
from the location after 1 January. Asking by location and date, as below,
needs no change.

### 2027: Sarawak

From 1 January 2027 Sarawak has 12 zones instead of 9 (Jabatan Mufti Sarawak's,
and JAKIM's with the same times). For 2027 dates the API answers with these;
2026 dates still get the nine old zones.

**JAKIM reused the codes:** `SWK01`–`SWK09` mean other places from 1 January.

| Code | Until 31 December 2026 | From 1 January 2027 |
|---|---|---|
| `SWK01` | Limbang, Lawas | Bario, Ba'kelalan |
| `SWK02` | Miri, Marudi | Merapok |
| `SWK03` | Bintulu, Belaga | Lawas, Limbang |
| `SWK04` | Sibu, Mukah, Kapit | Belaga, Sungai Asap |
| `SWK05` | Sarikei | Miri, Marudi |
| `SWK06` | Sri Aman, Betong | Bintulu |
| `SWK07` | Serian, Samarahan | Kapit, Song |
| `SWK08` | Kuching | Sibu, Mukah |
| `SWK09` | Kampung Patarikan | Sarikei |
| `SWK10` | – | Sri Aman, Betong |
| `SWK11` | – | Serian, Samarahan |
| `SWK12` | – | Kuching |

If your app stores a zone code, look it up again from the location after 1
January, and drop the 2027 times you saved for `SWK01`–`SWK09` before 31
December 2026: the API had JAKIM's old zones for them until then. Don't use a
code from one source with times from another during the change.

### Malaysia: JAKIM's times

Both v2 and v3 have JAKIM's times, Dhuha included. v3 also has the one place
JAKIM has no zone for: the top of Penang Hill, where Mufti Pulau Pinang has
Syuruk 4 minutes earlier and Maghrib 4 minutes later. There, v2's by-location
answer has a `note` that says so. It's for people to read; your app can ignore
it. v3 gives a permanent area ID instead of a zone code, so a reused code can't
catch you out.

---

## Countries

| Country | Code | Authority | Zones |
|---------|------|-----------|-------|
| Malaysia | `MY` | [JAKIM e-Solat](https://www.e-solat.gov.my) | 69 |
| Singapore | `SG` | [MUIS](https://data.gov.sg) | 1 |
| Indonesia | `ID` | [Kemenag](https://equran.id) | 517 |
| Brunei | `BN` | [KHEU / MORA](https://www.mora.gov.bn) | 4 |
| Sri Lanka | `LK` | [ACJU](https://www.acju.lk) | 13 |
| United Arab Emirates | `AE` | [AWQAF](https://www.awqaf.gov.ae) | 60 |
| Saudi Arabia | `SA` | [KACST (Umm al-Qura)](https://www.ummulqura.org.sa) | 173 |
| Qatar | `QA` | [Ministry of Awqaf and Islamic Affairs](https://www.islam.gov.qa) | 1 |
| Oman | `OM` | Ministry of Endowments and Religious Affairs (official method) | 101 |
| Turkey | `TR` | [Diyanet](https://namazvakitleri.diyanet.gov.tr) | 865 |
| Bosnia and Herzegovina | `BA` | [Islamic Community in BiH (Vaktija)](https://vaktija.ba) | 118 |
| Serbia (Sandžak) | `RS` | Islamic Community in BiH (Vaktija) | 6 |
| Montenegro (Sandžak) | `ME` | Islamic Community in BiH (Vaktija) | 5 |
| Albania | `AL` | KMSH (Diyanet) | 20 |

`GET /v2/countries` always has the current list. Outside the official zones,
`POST /v2/prayer-times/by-location` still answers anywhere in the world: it
gives the official timetable inside a zone and times calculated the same way
as the simplesolat app elsewhere (`"source": "calculated"`, with the method
used). See [Prayer times for a location](#prayer-times-for-a-location).

---

## API v3

Location in, prayer times out. Choose v3 for a new app, or for the state
authority's times in Malaysia. We only ever add to v3: fields and endpoints
aren't renamed, removed or given a new meaning. New fields can appear, so have
your app ignore the ones it doesn't know.

In the answers, `imsak` is a few minutes before fajr (when to stop eating
before a fast), `syuruk` is sunrise and `dhuha` is the mid-morning prayer.
JAKIM is Malaysia's federal Islamic department; a mufti's office is a state's
own religious authority.

| Endpoint | Use it for |
|----------|------------|
| `POST /v3/prayer-times/by-location` | the times where your user is |
| `GET /v3/areas/{id}/prayer-times/month/{YYYY-MM}` | a place your user picked and you saved |

### Times by location

Send `lat`, `lng` and either `month` (`"YYYY-MM"`) or `date` (`"YYYY-MM-DD"`).
It works anywhere in the world.

```bash
curl -X POST https://api.simplesolat.com/v3/prayer-times/by-location \
  -H "Content-Type: application/json" \
  -d '{"lat": 3.7333, "lng": 115.4667, "month": "2027-01"}'
```

```json
{
  "source": "official",
  "country": {"code": "MY", "name": "Malaysia"},
  "area": {"id": "MY-SWK-BARIO", "name": "Bario", "state": "Sarawak"},
  "authority": "JAKIM",
  "method": null,
  "timezone": "Asia/Kuala_Lumpur",
  "check_again_after": "2027-01-05",
  "days": [
    {"date": "2027-01-01", "utc_offset": "+08:00", "imsak": "05:00", "fajr": "05:10",
     "syuruk": "06:20", "dhuha": "06:44", "dhuhr": "12:23", "asr": "15:46",
     "maghrib": "18:23", "isha": "19:34", "provisional": false}
  ]
}
```

(`days` has the whole month; one is shown.) Times are local `"HH:MM"` in
`timezone`. The date, a time and `utc_offset` make an exact moment, except
when a time [crosses midnight](#times-that-cross-midnight).

- **Every field is always there**, null when it doesn't apply. `dhuha` is null
  where the authority doesn't publish it, and `country` is null at sea and in
  a few places without a country code.
- **`provisional`** is true when a day comes from a stand-in source until the
  authority publishes. Ask for that month again later.
- **`area.id` is permanent.** It's never changed or reused, even when the
  authority redraws or renumbers its zones. In Malaysia it's our own ID, not a
  JAKIM code, so don't use it with JAKIM's API. In other countries it's the
  same code as in v2. Treat it as plain text, capitals
  included; don't take it apart.
- **`check_again_after`** is 7 days from today, whichever dates you asked for
  (the example was asked on 29 December). Keep the answer on the device, and
  once that date has passed, ask again **with the location**: times get
  corrected, and an area can be split into two. If the phone is offline, keep
  showing the times you have and try again later.
- **`authority`** is whose times these are; show it with the times, but don't
  write code that depends on its wording. In Malaysia
  that's JAKIM, except where JAKIM has no zone (the top of Penang Hill: Mufti
  Pulau Pinang).
- Outside the official zones, `source` is `"calculated"`, `area` and `authority`
  are null, and `method` says how, as in v2. This can also happen just off the
  coast.

### Places your user picks

If your user searches for a place instead of using GPS, get its coordinates
from your map or place search and ask by location. Save **the coordinates and
`area.id`** together. The coordinates let you ask again after an area is split;
the ID alone can't tell you which part the place is in now.

### Months that aren't published yet

Authorities often publish next year's times only late in the year. Until then
an official area answers `no_prayer_times` (404); keep what you have and try
again in a day or so. If only part of a month is out, `days` has just those
days, so look days up by `date` and not by position.

### Times that cross midnight

Far from the equator in summer, isha can fall after midnight, and fajr or
imsak before it. They stay with the day they belong to, so start from `dhuhr`:

- Going forward (asr, maghrib, isha), a time earlier than the one before it is
  on the **next** day: maghrib `"20:58"`, isha `"00:02"`.
- Going back (syuruk, fajr, imsak), a time later than the one after it is on
  the **previous** day: fajr `"00:04"`, imsak `"23:54"`.

Check this before you set an alarm. It doesn't happen in Malaysia or its
neighbours.

Near the poles, days when the sun doesn't rise or set can't be calculated and
are left out of `days`; if that's every day asked for, the answer is
`cannot_calculate` (422).

### Times for a saved area

```bash
curl https://api.simplesolat.com/v3/areas/MY-SWK-BARIO/prayer-times/month/2027-01
```

The answer is the same as by location. An ID keeps working after a split, but
only for the part that kept it, so ask by location whenever you have one. IDs
come from by-location answers; a JAKIM code doesn't work here.

There's no call for just a zone, on purpose: times and zones from different
places don't mix. Errors look like [v2's](#errors):

| Code | Status | What to do |
|------|--------|------------|
| `invalid_request`, `invalid_location`, `invalid_date`, `invalid_month` | 400 | fix the request |
| `area_not_found` | 404 | ask by location to get the ID |
| `no_prayer_times` | 404 | not published yet: try again in a day or so |
| `unknown_path`, `method_not_allowed` | 404, 405 | check the address and GET or POST |
| `cannot_calculate` | 422 | no sunrise or sunset there on those dates |
| `internal_error` | 500 | our bug: please report it |
| `data_source_unavailable` | 502 | try again soon |

### Moving from v2

v2 stays, and you don't have to move. If you do:

| v2 `/v2/prayer-times/by-location` | v3 `/v3/prayer-times/by-location` |
|----|----|
| `zone` | `area.id` (in Malaysia a different value: replace saved codes by asking by location) |
| `location` | `area.name` (in Malaysia one district, not the whole zone) |
| `state` | `area.state` |
| `country`, `country_name` | `country.code`, `country.name` |
| `data` | `days` |
| fields left out when they don't apply | always there, null |
| `provisional` only when true | always there |
| Malaysia: JAKIM's times | the same, plus the top of Penang Hill |

The request, `source`, `timezone`, `authority`, `method` and each day's times
have the same names and format as in v2.

---

## API v2

One URL per kind of request, no optional query parameters. All responses are
JSON; lists come as `{"data": [...]}`, single items as `{"data": {...}}`.

### Prayer times for a location

`POST /v2/prayer-times/by-location` with `{"lat": ..., "lng": ..., "date": "YYYY-MM-DD"}`
(or `"month": "YYYY-MM"` instead of `date`). Works anywhere in the world, the
same way the simplesolat app does:

- In an official zone: the authority's timetable, `"source": "official"`,
  with `zone`, `location`, `authority` (same times as the zone endpoints).
- Anywhere else: calculated, `"source": "calculated"`, `zone` null, with the
  `method` used: the country's method from simplesolat-data's `methods.yaml`
  (default Muslim World League), Shafi'i Asr, imsak 10 minutes before fajr, no
  dhuha. The country comes from the world map in simplesolat-data (Natural
  Earth), the time zone from the coordinates.

```json
{
  "source": "calculated",
  "zone": null,
  "country": "NZ",
  "country_name": "New Zealand",
  "timezone": "Pacific/Auckland",
  "method": {"code": "MuslimWorldLeague", "label": "Muslim World League",
             "fajr_angle": 18.0, "isha_angle": 17.0, "asr": "shafi"},
  "data": [
    {"date": "2026-11-10", "utc_offset": "+13:00", "imsak": "04:18", "fajr": "04:28",
     "syuruk": "06:07", "dhuhr": "13:06", "asr": "16:53", "maghrib": "20:03", "isha": "21:36"}
  ]
}
```

`data` is always a list (one day for `date`). Times are local `"HH:MM"` in
`timezone`; `utc_offset` is that zone's offset on the day, so date + time +
offset is an exact moment even across daylight saving changes. A day with
`"provisional": true` comes from a stand-in source until the authority
publishes; fetch it again later.

The zone is the one in force on the requested date: authorities redraw zones
from time to time, and the API follows from the date they take effect. A
month request uses the zone of the month.

`GET /v2/methods` lists the calculation methods, the default, and which
countries use which method.

Calculated times match the app's to the minute: the calculation is a port of
[adhan-js](https://github.com/batoulapps/adhan-js), the app's library. Far
from the equator in summer, when it never gets fully dark, fajr and isha are
kept no further from sunrise and sunset than the middle of the night. Near the
poles, days when the sun doesn't rise or set are left out; if that's every day
asked for, the answer is `cannot_calculate` (422).

In those summers isha can fall after midnight, and fajr or imsak before it; see
[Times that cross midnight](#times-that-cross-midnight).

### Prayer times for a zone code

| Endpoint | `data` |
|----------|--------|
| `GET /v2/zones/{zone}/prayer-times/day/{YYYY-MM-DD}` | one day (object) |
| `GET /v2/zones/{zone}/prayer-times/month/{YYYY-MM}` | every day of the month (list) |
| `GET /v2/zones/{zone}/prayer-times/year/{YYYY}` | every day of the year (list) |

Each day has `date`, `imsak`, `fajr`, `syuruk`, `dhuhr`, `asr`, `maghrib` and
`isha`, plus `dhuha` where the authority publishes it (Malaysia, Brunei,
Indonesia). Times are `"HH:MM"`, 24-hour, local to the zone's `timezone`. Days
the authority hasn't published yet are left out; if none are published the
response is `no_prayer_times` (404). Provisional days carry
`"provisional": true`.

### Just the zone for a location

`POST /v2/zones/by-location` with `{"lat": <-90..90>, "lng": <-180..180>}`,
optionally `"date": "YYYY-MM-DD"` for the zone in force on that date
(default: today). Outside the official zones it answers `no_official_zone`
(404).

```json
{
  "data": {
    "zone": "WLY01",
    "country": "MY",
    "state": "W.P. Kuala Lumpur",
    "location": "Kuala Lumpur, Putrajaya",
    "timezone": "Asia/Kuala_Lumpur",
    "authority": "JAKIM",
    "district": "Kuala Lumpur"
  }
}
```

It's a POST so the location stays out of URLs, caches and logs; the API
doesn't log it. Lookups use the same district maps as the simplesolat app.

### Zones and countries

| Endpoint | Returns |
|----------|---------|
| `GET /v2/zones` | every zone |
| `GET /v2/zones/{zone}` | one zone |
| `GET /v2/countries` | every country (`code`, `name`, `authority`) |
| `GET /v2/countries/{country}` | one country |
| `GET /v2/countries/{country}/zones` | that country's zones |

A zone has `zone`, `country`, `state`, `location`, `timezone` and `authority`.
Zone codes are unique across countries (`WLY01`, `SGP01`, `DKI02`, `BRN01`...).
`authority` is the zone's own when it differs from the rest of the country
(Selangor's 2027 district zones `MFSGR01`–`09`: `Mufti Selangor`).

Zone codes follow the authority, which redraws its zones from time to time
(JAKIM moved Rompin from PHG02 into the new PHG07 in 2025). Look the zone up
from the location again rather than storing it, and take a zone's times from
the same place as the zone.

### Errors

```json
{"error": {"code": "zone_not_found", "message": "no zone 'XYZ01'; see /v2/zones"}}
```

| Code | Status |
|------|--------|
| `invalid_request`, `invalid_date`, `invalid_month`, `invalid_year`, `invalid_location` | 400 |
| `zone_not_found`, `country_not_found`, `no_official_zone`, `no_prayer_times` | 404 |
| `cannot_calculate` | 422: the sun doesn't rise or set there on those dates |
| `internal_error` | 500: a bug; please report it |
| `data_source_unavailable` | 502: simplesolat-data couldn't be reached; try again |

### Caching

Everything is fetched from the simplesolat-data CDN on demand and kept in
memory.

- **New data shows within about 5 minutes.** Every
  `DATA_VERSION_CHECK_INTERVAL` the API reads the CDN's small `version.json`
  and refreshes what changed: the zones and maps, the prayer times, or both.
  The cache times below are the fallback for when that file can't be read.
- **Zones and countries**: cached for `ZONES_CACHE_TTL`.
- **District maps** (for `by-location`): loaded together at startup, cached for `ZONES_CACHE_TTL`.
- **Prayer times**: one cache entry per month file. Published months are cached
  for `PRAYER_TIMES_CACHE_TTL`; months not published yet for the shorter
  `PRAYER_TIMES_MISSING_CACHE_TTL`, so new months show up sooner.
- **CDN failures** are never cached. If a refetch fails, the last good copy is
  served (zones and maps indefinitely, months for up to 30 days).

**In your app:** the API is free and run by one person, without an uptime
guarantee (about 99.9% so far). Fetch a month at a time, keep it on the
phone, and retry later if a request fails; then a short outage never shows.
Changes to v2 only ever add fields or endpoints.

---

## API v1 (legacy)

Kept for simplesolat app 1.0.x installs. New code should use v2.

| Endpoint | Returns |
|----------|---------|
| `GET /prayer-times/by-zone/{zone}?from=YYYY-MM-DD&to=YYYY-MM-DD` | times as Unix timestamps, up to 750 days |
| `GET /zones?country=MY` | zones |
| `GET /countries` | countries with GeoJSON and mapping URLs |
| `GET /health` | `{"service": "simplesolat-api", "status": "ok"}` (doesn't touch the CDN) |
| `GET /ready` | 200 once the zones and maps are loaded, 503 before (use it as the readiness check of your own copy) |

---

## Run your own copy

The API has no database: it reads the public simplesolat-data CDN (or your own
copy of it, via `DATA_BASE_URL`). It uses roughly 110 MB of memory with the maps loaded.

### Docker Compose

```yaml
services:
  simplesolat-api:
    image: ghcr.io/ragibkl/simplesolat-api:latest
    ports:
      - 3000:3000
```

### CLI Usage

```bash
# Start API server (default)
simplesolat-api
simplesolat-api serve
```

### Environment Variables

| Variable | Required | Default | Description |
|----------|----------|---------|-------------|
| `DATA_BASE_URL` | No | `https://simplesolat-data.netlify.app` | simplesolat-data CDN |
| `ZONES_CACHE_TTL` | No | `1d` | Cache time for zones and countries |
| `PRAYER_TIMES_CACHE_TTL` | No | `1d` | Cache time for a published month |
| `PRAYER_TIMES_MISSING_CACHE_TTL` | No | `1h` | Cache time for a month not published yet |
| `DATA_VERSION_CHECK_INTERVAL` | No | `5m` | How often to check the CDN for new data (`0` = never) |
| `PORT` | No | `3000` | API server port |
| `RUST_LOG` | No | `info` | Log level |

Durations take `s`, `m`, `h` or `d` (e.g. `30m`).

---

## Development

```bash
# Start API
cargo run

# Unit tests (the data_repo ones hit the live CDN)
cargo test --lib

# E2E tests, against the API running on localhost:3000
cargo test --test e2e
```

---

## Related Projects

- [simplesolat-data](https://github.com/ragibkl/simplesolat-data) — Centralized prayer times data repo (zones, mappings, GeoJSON)
- [simplesolat](https://github.com/ragibkl/simplesolat) — the app (Android and iPhone), [simplesolat.com](https://simplesolat.com)

Found a wrong time or zone? Please open an issue or pull request on
[simplesolat-data](https://github.com/ragibkl/simplesolat-data): the API only
serves what's there.

---

## License

MIT
