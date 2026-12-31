//! /v3 against a fake CDN (no network, no running server needed).
//!
//! Malaysia (MY) has two districts side by side: Miri (lng 1-2), which moves
//! from JAKIM's SWK02 to the mufti's MFSWK05 in 2027, and Bario (lng 2-3),
//! which only the apps' map has. XX has one zone and no area table.

use axum::{Router, http::StatusCode, http::Uri};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

const LONG: Duration = Duration::from_secs(3600);

fn square(name: &str, lng: i32) -> String {
    let (a, b) = (lng, lng + 1);
    format!(
        r#"{{"type":"Feature","properties":{{"shapeName":"{name}"}},"geometry":{{"type":"Polygon","coordinates":[[[{a},1],[{b},1],[{b},2],[{a},2],[{a},1]]]}}}}"#
    )
}

fn map(shapes: &[String]) -> String {
    format!(r#"{{"type":"FeatureCollection","features":[{}]}}"#, shapes.join(","))
}

fn month(date: &str, maghrib: &str, dhuha: bool) -> String {
    let dhuha = if dhuha { r#""dhuha":"07:30","# } else { "" };
    format!(
        r#"[{{"date":"{date}","imsak":"05:50","fajr":"06:00","syuruk":"07:10",{dhuha}"dhuhr":"13:15","asr":"16:40","maghrib":"{maghrib}","isha":"20:30"}}]"#
    )
}

fn cdn(base: &str, path: &str) -> Option<String> {
    Some(match path {
        "/countries.yaml" => format!(
            "countries:\n  - code: MY\n    name: Malaysia\n    source: JAKIM\n    geojson: {base}/geojson/apps.json\n    mapping: {base}/mappings/apps.json\n    shape_property: shapeName\n    maps:\n      - from: \"2026-01-01\"\n        geojson: {base}/geojson/jakim.json\n        mapping: {base}/mappings/jakim.json\n  - code: XX\n    name: Xland\n    source: X Council\n    geojson: {base}/geojson/xx.json\n    mapping: {base}/mappings/xx.json\n    shape_property: shapeName\n"
        ),
        "/zones/MY.yaml" => "zones:\n  - {code: SWK02, country: MY, state: Sarawak, location: Miri, timezone: Asia/Kuala_Lumpur}\n  - {code: MFSWK01, country: MY, state: Sarawak, location: Bario, timezone: Asia/Kuala_Lumpur, source: Mufti Sarawak, hidden: true}\n  - {code: MFSWK05, country: MY, state: Sarawak, location: Miri, timezone: Asia/Kuala_Lumpur, source: Mufti Sarawak, hidden: true}\n  - {code: SWK05, country: MY, state: Sarawak, location: Sarikei, timezone: Asia/Kuala_Lumpur, renamed: [{from: 2027-01-01, location: Miri}], files: [{from: 2027-01-01, zone: MFSWK05}, {from: 2028-01-01, zone: SWK05}]}\n".into(),
        "/zones/XX.yaml" => "zones:\n  - {code: XX01, country: XX, state: West, location: Xtown, timezone: Europe/Istanbul}\n".into(),
        "/areas/MY.yaml" => "areas:\n  - { id: MY-SWK-MIRI, name: Miri, state: Sarawak, shape: Miri, zones: { 2026-01-01: SWK02, 2027-01-01: MFSWK05 } }\n  - { id: MY-SWK-BARIO, name: Bario, state: Sarawak, shape: Bario, zones: { 2026-01-01: SWK02, 2027-01-01: MFSWK01 } }\n".into(),
        "/geojson/apps.json" => map(&[square("Miri", 1), square("Bario", 2)]),
        "/geojson/jakim.json" => map(&[square("Miri", 1), square("Miri", 2)]),
        "/geojson/xx.json" => map(&[square("Xtown", 10)]),
        "/geojson/world-adm0-20261028.json" => map(&[]),
        "/mappings/jakim.json" | "/mappings/apps.json" => r#"{"Miri":{"zone":"SWK02","state":"Sarawak"}}"#.into(),
        "/mappings/xx.json" => r#"{"Xtown":{"zone":"XX01","state":"WEST"}}"#.into(),
        "/methods.yaml" => "default: MWL\nmethods:\n  MWL: {label: Muslim World League, fajr_angle: 18, isha_angle: 17}\ncountries: {}\n".into(),
        "/prayer-times/MY/MY-SWK-MIRI/2026-12.json" => month("2026-12-31", "18:20", true),
        "/prayer-times/MY/MY-SWK-MIRI/2027-01.json" => month("2027-01-01", "18:21", true),
        "/prayer-times/MY/MY-SWK-BARIO/2027-01.json" => month("2027-01-01", "18:11", false),
        "/prayer-times/MY/SWK02/2026-12.json" => month("2026-12-31", "18:20", true),
        "/prayer-times/MY/SWK02/2027-01.json" => month("2027-01-01", "18:25", true),
        // SWK05's own files keep the code's old meaning in 2027.
        "/prayer-times/MY/SWK05/2026-12.json" => month("2026-12-31", "18:38", true),
        "/prayer-times/MY/SWK05/2027-01.json" => month("2027-01-01", "18:39", true),
        "/prayer-times/MY/SWK05/2028-01.json" => month("2028-01-01", "18:27", true),
        "/prayer-times/MY/MFSWK05/2027-01.json" => month("2027-01-01", "18:26", true),
        "/prayer-times/XX/XX01/2027-07.json" => month("2027-07-01", "20:40", false),
        _ => return None,
    })
}

async fn serve(router: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    url
}

async fn api() -> String {
    api_and_store().await.0
}

async fn api_and_store() -> (String, Arc<simplesolat_api::store::DataStore>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let files = base.clone();
    let fake = Router::new().fallback(move |uri: Uri| {
        let found = cdn(&files, uri.path());
        async move {
            match found {
                Some(body) => (StatusCode::OK, body),
                None => (StatusCode::NOT_FOUND, String::new()),
            }
        }
    });
    tokio::spawn(async move { axum::serve(listener, fake).await.unwrap() });
    let store = Arc::new(simplesolat_api::store::DataStore::new(base, LONG, LONG, LONG));
    (serve(simplesolat_api::routes::create_app_router(store.clone())).await, store)
}

async fn locate(api: &str, body: Value) -> (u16, Value) {
    let r = reqwest::Client::new()
        .post(format!("{api}/v3/prayer-times/by-location"))
        .json(&body)
        .send()
        .await
        .unwrap();
    (r.status().as_u16(), r.json().await.unwrap())
}

async fn area(api: &str, id: &str, month: &str) -> (u16, Value) {
    let r = reqwest::get(format!("{api}/v3/areas/{id}/prayer-times/month/{month}")).await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap())
}

#[tokio::test]
async fn an_area_answers_with_its_id_times_and_authority() {
    let api = api().await;
    let (status, a) = locate(&api, json!({"lat": 1.5, "lng": 2.5, "month": "2027-01"})).await;
    assert_eq!(status, 200, "{a}");
    assert_eq!(a["source"], "official");
    assert_eq!(a["country"], json!({"code": "MY", "name": "Malaysia"}));
    assert_eq!(a["area"], json!({"id": "MY-SWK-BARIO", "name": "Bario", "state": "Sarawak"}));
    assert_eq!(a["authority"], "Mufti Sarawak");
    assert_eq!(a["timezone"], "Asia/Kuala_Lumpur");
    assert_eq!(a["days"][0]["maghrib"], "18:11");
    assert_eq!(a["days"][0]["utc_offset"], "+08:00");
    // Null, not left out, where it isn't published.
    assert!(a["days"][0].as_object().unwrap().contains_key("dhuha"));
    assert!(a["days"][0]["dhuha"].is_null());

    let (status, by_id) = area(&api, "MY-SWK-BARIO", "2027-01").await;
    assert_eq!(status, 200);
    assert_eq!(by_id, a, "the ID gives the same answer as the location");
}

#[tokio::test]
async fn the_id_stays_when_the_source_changes() {
    let api = api().await;
    let (_, before) = locate(&api, json!({"lat": 1.5, "lng": 1.5, "date": "2026-12-31"})).await;
    let (_, after) = locate(&api, json!({"lat": 1.5, "lng": 1.5, "date": "2027-01-01"})).await;
    assert_eq!((&before["area"]["id"], &before["authority"]), (&json!("MY-SWK-MIRI"), &json!("JAKIM")));
    assert_eq!((&after["area"]["id"], &after["authority"]), (&json!("MY-SWK-MIRI"), &json!("Mufti Sarawak")));
    assert_eq!(after["days"][0]["maghrib"], "18:21");
}

#[tokio::test]
async fn zone_codes_are_neither_given_nor_accepted_for_malaysia() {
    let api = api().await;
    for body in [
        json!({"lat": 1.5, "lng": 1.5, "month": "2026-12"}),
        json!({"lat": 1.5, "lng": 1.5, "month": "2027-01"}),
        json!({"lat": 1.5, "lng": 2.5, "month": "2027-01"}),
    ] {
        let (_, a) = locate(&api, body).await;
        assert!(!a.to_string().contains("SWK0"), "{a}");
    }
    for code in ["SWK02", "MFSWK05"] {
        let (status, a) = area(&api, code, "2027-01").await;
        assert_eq!(status, 404);
        assert_eq!(a["error"]["code"], "area_not_found");
        assert!(a["error"]["message"].as_str().unwrap().contains("zone code"));
    }
}

#[tokio::test]
async fn elsewhere_the_zone_code_is_the_id() {
    let api = api().await;
    let (status, a) = locate(&api, json!({"lat": 1.5, "lng": 10.5, "month": "2027-07"})).await;
    assert_eq!(status, 200, "{a}");
    assert_eq!(a["area"], json!({"id": "XX01", "name": "Xtown", "state": "West"}));
    assert_eq!(a["authority"], "X Council");
    assert_eq!(a["days"][0]["utc_offset"], "+03:00");
    assert_eq!(area(&api, "XX01", "2027-07").await.1, a);
}

#[tokio::test]
async fn just_off_the_map_takes_the_nearest_area() {
    let api = api().await;
    let (_, a) = locate(&api, json!({"lat": 0.985, "lng": 2.5, "month": "2027-01"})).await;
    assert_eq!(a["area"]["id"], "MY-SWK-BARIO");
}

#[tokio::test]
async fn outside_every_area_the_times_are_calculated() {
    let api = api().await;
    let (status, a) = locate(&api, json!({"lat": 40.0, "lng": 50.0, "month": "2027-02"})).await;
    assert_eq!(status, 200, "{a}");
    assert_eq!(a["source"], "calculated");
    assert!(a["area"].is_null() && a["authority"].is_null());
    assert_eq!(a["method"]["code"], "MWL");
    assert_eq!(a["days"].as_array().unwrap().len(), 28);
}

#[tokio::test]
async fn it_says_when_to_check_again() {
    let api = api().await;
    let (_, a) = locate(&api, json!({"lat": 1.5, "lng": 1.5, "month": "2027-01"})).await;
    let after: chrono::NaiveDate = a["check_again_after"].as_str().unwrap().parse().unwrap();
    let today = chrono::Utc::now().with_timezone(&chrono_tz::Asia::Kuala_Lumpur).date_naive();
    let days = (after - today).num_days();
    assert!((6..=7).contains(&days), "{days}");
}

#[tokio::test]
async fn bad_requests_and_unpublished_months() {
    let api = api().await;
    for (body, code) in [
        (json!({"lat": 1.5, "lng": 1.5}), "invalid_request"),
        (json!({"lat": 1.5, "lng": 1.5, "month": "2027-01", "date": "2027-01-01"}), "invalid_request"),
        (json!({"lat": 91, "lng": 1.5, "month": "2027-01"}), "invalid_location"),
        (json!({"lat": 1.5, "lng": 1.5, "month": "2027-13"}), "invalid_month"),
    ] {
        let (status, a) = locate(&api, body).await;
        assert_eq!((status, a["error"]["code"].as_str().unwrap()), (400, code));
    }
    let (status, a) = locate(&api, json!({"lat": 1.5, "lng": 1.5, "month": "2029-01"})).await;
    assert_eq!((status, a["error"]["code"].as_str().unwrap()), (404, "no_prayer_times"));
    let (status, a) = area(&api, "MY-SWK-NOWHERE", "2027-01").await;
    assert_eq!((status, a["error"]["code"].as_str().unwrap()), (404, "area_not_found"));
}

#[tokio::test]
async fn unknown_paths_and_methods_answer_json_too() {
    let api = api().await;
    for (path, status, code) in [
        ("/v3/zones", 404, "unknown_path"),
        ("/v3/prayer-times/by-location", 405, "method_not_allowed"),
    ] {
        let r = reqwest::get(format!("{api}{path}")).await.unwrap();
        assert_eq!(r.status().as_u16(), status);
        let a: Value = r.json().await.unwrap();
        assert_eq!(a["error"]["code"], code);
    }
}

#[tokio::test]
async fn near_the_poles_days_without_a_sunrise_are_left_out() {
    let api = api().await;
    let (status, a) = locate(&api, json!({"lat": 69.65, "lng": 18.95, "month": "2027-05"})).await;
    let days = a["days"].as_array().unwrap().len();
    assert!(status == 200 && (1..31).contains(&days), "{days}");
    let (status, a) = locate(&api, json!({"lat": 69.65, "lng": 18.95, "date": "2027-06-21"})).await;
    assert_eq!((status, a["error"]["code"].as_str().unwrap()), (422, "cannot_calculate"));
}

#[tokio::test]
async fn it_is_ready_once_the_maps_are_loaded() {
    let (api, store) = api_and_store().await;
    let ready = || async { reqwest::get(format!("{api}/ready")).await.unwrap().status().as_u16() };
    assert_eq!(ready().await, 503);
    store.warm_up().await;
    assert_eq!(ready().await, 200);
}

#[tokio::test]
async fn absurd_dates_dont_crash() {
    let api = api().await;
    for date in ["+262142-12-31", "-262143-01-01", "+99999-01-01"] {
        let (status, a) = locate(&api, json!({"lat": 40, "lng": 50, "date": date})).await;
        assert_ne!(status, 500, "{date} {a}");
    }
}

#[tokio::test]
async fn v2_says_when_the_states_times_differ() {
    let api = api().await;
    let v2 = |date: &'static str| {
        let request = reqwest::Client::new()
            .post(format!("{api}/v2/prayer-times/by-location"))
            .json(&json!({"lat": 1.5, "lng": 2.5, "month": date}));
        async move { request.send().await.unwrap().json::<Value>().await.unwrap() }
    };
    let a = v2("2027-01").await;
    assert_eq!(a["zone"], "SWK02");
    assert_eq!(a["data"][0]["maghrib"], "18:25", "v2 stays on JAKIM's times");
    let note = a["note"].as_str().unwrap();
    assert!(note.contains("SWK02") && note.contains("/v3/"), "{note}");
    // JAKIM is the source then: no note.
    let a = v2("2026-12").await;
    assert!(a["data"].is_array() && a.get("note").is_none(), "{a}");
}

#[tokio::test]
async fn a_reused_code_reads_the_files_of_its_new_meaning() {
    let api = api().await;
    let get = |path: &'static str| {
        let request = reqwest::get(format!("{api}{path}"));
        async move { request.await.unwrap().json::<Value>().await.unwrap() }
    };
    for (path, maghrib) in [
        ("/v2/zones/SWK05/prayer-times/day/2026-12-31", "18:38"),
        ("/v2/zones/SWK05/prayer-times/day/2027-01-01", "18:26"),
        ("/v2/zones/SWK05/prayer-times/day/2028-01-01", "18:27"),
    ] {
        let a = get(path).await;
        assert_eq!((&a["zone"], &a["data"]["maghrib"]), (&json!("SWK05"), &json!(maghrib)), "{path}");
    }
}
