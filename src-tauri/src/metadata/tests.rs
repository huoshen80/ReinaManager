use serde_json::Value;

use std::collections::{BTreeSet, VecDeque};
use std::sync::Mutex;

use async_trait::async_trait;
use serde_json::json;

use super::provider::{Context, Source, registry};
use super::transport::{Error, Request, Result, Transport};

const BASELINE: &str = include_str!("tests/provider_contract.json");

#[test]
fn baseline_records_search_and_details_for_every_current_source() {
    let baseline: Value = serde_json::from_str(BASELINE).unwrap();
    let cases = baseline["cases"].as_array().unwrap();
    let actual: BTreeSet<_> = cases
        .iter()
        .map(|case| {
            assert_eq!(
                case["requests"].as_array().unwrap().len(),
                case["responses"].as_array().unwrap().len()
            );
            (
                case["source"].as_str().unwrap(),
                case["operation"].as_str().unwrap(),
            )
        })
        .collect();
    let expected: BTreeSet<_> = [
        "bgm",
        "vndb",
        "hikarinagi",
        "ymgal",
        "kun",
        "dlsite",
        "erogamescape",
    ]
    .into_iter()
    .flat_map(|source| [(source, "search"), (source, "get")])
    .collect();
    assert_eq!(actual, expected);
    assert_eq!(cases.len(), expected.len());
}

struct Replay {
    steps: Mutex<VecDeque<(Value, Value)>>,
}

#[async_trait]
impl Transport for Replay {
    async fn send(&self, mut request: Request) -> Result<String> {
        let (expected, reply) = self
            .steps
            .lock()
            .unwrap()
            .pop_front()
            .expect("出现基线外的请求");
        let mut query = request
            .url
            .query_pairs()
            .into_owned()
            .filter(|(key, _)| key != "client_secret")
            .collect::<Vec<_>>();
        query.sort_unstable();
        if request.url.query().is_some() {
            request.url.set_query(None);
            request.url.query_pairs_mut().extend_pairs(query);
        }
        let actual = json!({
            "url": request.url,
            "method": request.method.as_str(),
            "body": request.body,
            "authenticated": request.headers.iter().any(|(key, _)| key.eq_ignore_ascii_case("authorization")),
        });
        assert_eq!(actual, expected);
        if let Some(status) = reply["$status"].as_u64() {
            let mut error = Error::new("http_response_error", "基线 HTTP 错误");
            error.status = Some(status as u16);
            error.body = reply.get("body").cloned().map(Box::new);
            return Err(error);
        }
        Ok(match reply {
            Value::String(html) => html,
            json => json.to_string(),
        })
    }
}

#[tokio::test]
async fn native_providers_replay_recorded_typescript_contract() {
    let baseline: Value = serde_json::from_str(BASELINE).unwrap();
    for case in baseline["cases"].as_array().unwrap() {
        let source: Source = serde_json::from_value(case["source"].clone()).unwrap();
        let operation = case["operation"].as_str().unwrap();
        let input = case["input"].as_str().unwrap();
        let requests = case["requests"].as_array().unwrap();
        let responses = case["responses"].as_array().unwrap();
        let replay = Replay {
            steps: Mutex::new(
                requests
                    .iter()
                    .cloned()
                    .zip(responses.iter().cloned())
                    .collect(),
            ),
        };
        let context = Context {
            transport: &replay,
            token: Some("fixture-token"),
            language: baseline["language"].as_str().unwrap(),
            spoiler_level: baseline["spoiler_level"].as_u64().unwrap() as u8,
            references_only: false,
        };
        let provider = registry(source);
        let actual = match operation {
            "search" => json!(
                provider
                    .search(&context, input, baseline["limit"].as_u64().unwrap() as u32)
                    .await
                    .unwrap_or_else(|error| panic!("{source:?} {operation} {error:?}"))
            ),
            "get" => json!(
                provider
                    .get(&context, input)
                    .await
                    .unwrap_or_else(|error| panic!("{source:?} {operation} {error:?}"))
            ),
            _ => unreachable!(),
        };
        assert_json(
            &actual,
            &case["expected"],
            &format!("{source:?} {operation}"),
        );
        assert!(
            replay.steps.lock().unwrap().is_empty(),
            "{source:?} {operation} 漏发请求"
        );
    }
}

fn assert_json(actual: &Value, expected: &Value, path: &str) {
    match (actual, expected) {
        (Value::Number(actual), Value::Number(expected)) => {
            assert_eq!(actual.as_f64(), expected.as_f64(), "{path}");
        }
        (Value::Array(actual), Value::Array(expected)) => {
            assert_eq!(actual.len(), expected.len(), "{path}");
            for (index, (actual, expected)) in actual.iter().zip(expected).enumerate() {
                assert_json(actual, expected, &format!("{path}[{index}]"));
            }
        }
        (Value::Object(actual), Value::Object(expected)) => {
            assert_eq!(
                actual.keys().collect::<Vec<_>>(),
                expected.keys().collect::<Vec<_>>(),
                "{path}"
            );
            for (key, expected) in expected {
                assert_json(&actual[key], expected, &format!("{path}.{key}"));
            }
        }
        _ => assert_eq!(actual, expected, "{path}"),
    }
}

fn requested(method: &str, url: &str, body: Value, authenticated: bool) -> Value {
    json!({ "method": method, "url": url, "body": body, "authenticated": authenticated })
}

fn test_context(replay: &Replay) -> Context<'_> {
    Context {
        transport: replay,
        token: Some("fixture-token"),
        language: "zh-CN",
        spoiler_level: 0,
        references_only: false,
    }
}

#[tokio::test]
async fn external_lookup_checks_identity_and_keeps_distinct_game_ids() {
    let replay = Replay {
        steps: Mutex::new(VecDeque::from([
            (
                requested(
                    "GET",
                    "https://api.hikarinagi.org/v4/lookup?site=VNDB&type=GALGAME&values=v2002%2Cv2%2Cv3",
                    Value::Null,
                    true,
                ),
                json!({"data":{"items":[
                    {"value":"v1","matches":[{"type":"GALGAME","id":1}]},
                    {"value":"v3","matches":[]},
                    {"value":"v2","matches":[{"type":"GALGAME","id":2}]},
                    {"value":"v2002","matches":[
                        {"type":"GALGAME","id":626},{"type":"GALGAME","id":1479},
                        {"type":"GALGAME","id":626},{"type":"CHARACTER","id":123}
                    ]}
                ]}}),
            ),
            (
                requested(
                    "GET",
                    "https://api.nextmoe.dev/v2/catalog/works?fields=medium%2Crefs&include=refs&nsfw=true&refs=bangumi%3A3154%2Cbangumi%3A2%2Cbangumi%3A3",
                    Value::Null,
                    false,
                ),
                json!({"items":[
                    {"id":"60","medium":"galgame","refs":[
                        {"source":"bangumi","external_id":"3154"},{"source":"bangumi","external_id":"2"},
                        {"source":"bangumi","external_id":"2"},{"source":"bangumi","external_id":"4"}
                    ]},
                    {"id":"61","medium":"galgame","refs":[{"source":"anime","external_id":"3154"}]},
                    {"id":"62","medium":"manga","refs":[{"source":"bangumi","external_id":"3154"}]},
                    {"id":"63","medium":"doujin_game","refs":[{"source":"bangumi","external_id":"3154"}]}
                ]}),
            ),
        ])),
    };
    let ctx = test_context(&replay);
    let matches = registry(Source::Hikarinagi)
        .lookup_ids(
            &ctx,
            Source::Vndb,
            &["v2002".into(), "v2".into(), "v3".into()],
        )
        .await
        .unwrap();
    assert_eq!(
        json!(matches),
        json!({"v2002":["626","1479"],"v2":["2"],"v3":[]})
    );
    let anonymous = Context { token: None, ..ctx };
    let matches = registry(Source::Kun)
        .lookup_ids(
            &anonymous,
            Source::Bgm,
            &["3154".into(), "2".into(), "3".into()],
        )
        .await
        .unwrap();
    assert_eq!(
        json!(matches),
        json!({"3154":["60","63"],"2":["60"],"3":[]})
    );
    assert!(replay.steps.lock().unwrap().is_empty());
}

#[tokio::test]
async fn hikarinagi_steam_groups_versions_and_keeps_all_known_bundle_games() {
    let provider = registry(Source::Hikarinagi);
    let game = json!({"type":"GALGAME","id":17});
    let release = json!({"type":"RELEASE","id":999,"parents":[game]});
    let replay = Replay {
        steps: Mutex::new(VecDeque::from([(
            requested(
                "GET",
                "https://api.hikarinagi.org/v4/lookup?site=STEAM&type=RELEASE&values=1%2C2%2C3%2C4%2C5%2C6%2C7",
                Value::Null,
                true,
            ),
            json!({"data":{"items":[
                {"value":"1","matches":[release]},
                {"value":"2","matches":[release,{"type":"RELEASE","id":1000,"parents":[game]}]},
                {"value":"3","matches":[{"type":"RELEASE","parents":[game,{"type":"GALGAME","id":18}]}]},
                {"value":"4","matches":[]},
                {"value":"5","matches":[{"type":"RELEASE","parents":[{"type":"MANGA","id":19}]}]},
                {"value":"6","matches":[release,{"type":"RELEASE","id":1001,"parents":[{"type":"GALGAME","id":18}]}]},
                {"value":"7","matches":[release,{"type":"RELEASE","id":1002,"parents":[]}]}
            ]}}),
        )])),
    };
    let matches = provider
        .steam_ids(&test_context(&replay), &[1, 2, 3, 4, 5, 6, 7])
        .await
        .unwrap();
    assert_eq!(
        json!(matches),
        json!({
            "1":{"ids":["17"],"incomplete":false},
            "2":{"ids":["17"],"incomplete":false},
            "3":{"ids":["17","18"],"incomplete":false},
            "6":{"ids":["17","18"],"incomplete":false},
            "7":{"ids":["17"],"incomplete":true}
        })
    );
}

#[tokio::test]
async fn steam_search_keeps_candidates_instead_of_taking_the_first_game() {
    let lookup = requested(
        "GET",
        "https://api.hikarinagi.org/v4/lookup?site=STEAM&type=RELEASE&values=12",
        Value::Null,
        true,
    );
    let get = |id| {
        requested(
            "GET",
            &format!("https://api.hikarinagi.org/v4/galgames/{id}"),
            Value::Null,
            true,
        )
    };
    let replay = Replay {
        steps: Mutex::new(VecDeque::from([
            (
                lookup,
                json!({"data":{"items":[{"value":"12","matches":[
                    {"type":"RELEASE","parents":[{"type":"GALGAME","id":8},{"type":"GALGAME","id":9},{"type":"GALGAME","id":10}]}
                ]}]}}),
            ),
            (get(8), json!({"data":{"id":8,"title":{"original":"A"}}})),
            (get(9), json!({"$status":404})),
            (get(10), json!({"data":{"id":10,"title":{"original":"B"}}})),
        ])),
    };
    let drafts = registry(Source::Hikarinagi)
        .search_with_steam(&test_context(&replay), "Bundle", 1, Some(12))
        .await
        .unwrap();
    assert_eq!(drafts.len(), 2);
    assert_eq!(drafts[0].sources[0].external_id, "8");
    assert_eq!(drafts[1].sources[0].external_id, "10");
    assert!(
        drafts
            .iter()
            .all(|draft| json!(draft)["steam_match"] == "candidate")
    );
}

#[tokio::test]
async fn hikarinagi_steam_lookup_batches_and_propagates_auth_failures() {
    let provider = registry(Source::Hikarinagi);
    let lookup = |codes: &str| {
        requested(
            "GET",
            &format!("https://api.hikarinagi.org/v4/lookup?site=STEAM&type=RELEASE&values={codes}"),
            Value::Null,
            true,
        )
    };
    let ids: Vec<u32> = (1..=51).collect();
    let first = ids[..50]
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join("%2C");
    let replay = Replay {
        steps: Mutex::new(VecDeque::from([
            (lookup(&first), json!({"$status":503})),
            (
                lookup("51"),
                json!({"data":{"items":[{"value":"51","matches":[
                    {"type":"RELEASE","parents":[{"type":"GALGAME","id":87}]}
                ]}]}}),
            ),
            (lookup("1"), json!({"$status":401})),
        ])),
    };
    let ctx = test_context(&replay);
    assert_eq!(
        provider.steam_ids(&ctx, &ids).await.unwrap()[&51].ids,
        ["87"]
    );
    assert_eq!(
        provider.steam_ids(&ctx, &[1]).await.unwrap_err().status,
        Some(401)
    );
}

#[tokio::test]
async fn hikarinagi_v4_follows_merges_and_drops_conflicting_links() {
    let detail = |id| {
        requested(
            "GET",
            &format!("https://api.hikarinagi.org/v4/galgames/{id}"),
            Value::Null,
            true,
        )
    };
    let merged = |id| json!({"$status":404,"body":{"error":{"code":"WIKI_RESOURCE_MERGED","details":{"merged_into":id}}}});
    let replay = Replay {
        steps: Mutex::new(VecDeque::from([
            (detail(8), merged(9)),
            (
                detail(9),
                json!({"data":{"id":9, "title":{"original":"Game"}, "release":{"date":"2020"},
            "rating":{"average":null},"external_ids":[{"site":"VNDB","value":"v1"},{"site":"VNDB","value":"v2"}]}}),
            ),
            (detail(8), merged(8)),
        ])),
    };
    let ctx = test_context(&replay);
    let provider = registry(Source::Hikarinagi);
    let draft = provider.get(&ctx, "8").await.unwrap();
    assert_eq!(draft.sources.len(), 1);
    assert_eq!(draft.sources[0].external_id, "9");
    assert_eq!(draft.sources[0].data["date"], "2020");
    assert!(draft.sources[0].data.get("score").is_none());
    assert_eq!(provider.get(&ctx, "8").await.unwrap_err().status, Some(404));
}

#[tokio::test]
async fn hikarinagi_v4_records_keep_missing_fields_and_permission_errors_distinct() {
    use super::providers::hikarinagi_account::Action;
    let get = |suffix: &str| {
        requested(
            "GET",
            &format!("https://api.hikarinagi.org/v4/me{suffix}"),
            Value::Null,
            true,
        )
    };
    let patch = |body| {
        requested(
            "PATCH",
            "https://api.hikarinagi.org/v4/me/records/galgames/8",
            body,
            true,
        )
    };
    let status = json!({"status":"GOING"});
    let review = json!({"score":null,"review":{"text":"好","spoiler":false}});
    let page = json!({"items":[{"work":{"id":8},"record":{"status":"PLAN"}}],"meta":{"page":1,"page_size":100,"total_pages":1,"total_items":1}});
    let replay = Replay {
        steps: Mutex::new(VecDeque::from([
            (get(""), json!({"data":{"id":1,"avatar":{"url":"test"}}})),
            (
                get("/records?page=1&page_size=100&type=GALGAME"),
                json!({"data":page}),
            ),
            (get("/records/galgames/8"), json!({"data":null})),
            (get("/records/galgames/8"), json!({"$status":404})),
            (patch(status.clone()), json!({"data":status})),
            (patch(review.clone()), json!({"data":review})),
            (
                patch(status.clone()),
                json!({"$status":403,"body":{"error":{"code":"AUTH_FORBIDDEN"}}}),
            ),
            (
                patch(status.clone()),
                json!({"$status":403,"body":{"error":{"code":"USER_BANNED"}}}),
            ),
            (
                patch(status.clone()),
                json!({"$status":422,"body":{"error":{"code":"COMMON_VALIDATION_FAILED"}}}),
            ),
        ])),
    };
    let ctx = test_context(&replay);
    assert_eq!(
        Action::Profile.execute(&ctx).await.unwrap()["avatar"]["url"],
        "test"
    );
    assert_eq!(
        Action::RatesPage {
            page: 1,
            page_size: 100
        }
        .execute(&ctx)
        .await
        .unwrap(),
        page
    );
    let single = Action::WorkRate { id: "8".into() };
    assert_eq!(single.clone().execute(&ctx).await.unwrap(), Value::Null);
    assert_eq!(single.execute(&ctx).await.unwrap_err().status, Some(404));
    let save = |payload| Action::UpdateWorkRate {
        id: "8".into(),
        payload,
    };
    for payload in [status.clone(), review] {
        assert_eq!(save(payload).execute(&ctx).await.unwrap(), true);
    }
    for code in [
        "hikarinagi_scope_required",
        "hikarinagi_user_banned",
        "hikarinagi_validation_failed",
    ] {
        assert_eq!(
            save(status.clone()).execute(&ctx).await.unwrap_err().code,
            code
        );
    }
}

#[tokio::test]
async fn bgm_collections_distinguish_missing_scopes_from_other_failures() {
    use super::providers::bgm_account::Action;

    let payload = json!({"type": 3});
    for (status, description, expected) in [
        (
            403,
            "insufficient token scope",
            "bgm_collection_write_scope_required",
        ),
        (403, "forbidden", "http_response_error"),
        (401, "insufficient token scope", "http_response_error"),
    ] {
        let replay = Replay {
            steps: Mutex::new(VecDeque::from([(
                requested(
                    "POST",
                    "https://api.bgm.tv/v0/users/-/collections/8",
                    payload.clone(),
                    true,
                ),
                json!({"$status": status, "body": {"description": description}}),
            )])),
        };
        let error = Action::UpdateCollection {
            id: "8".into(),
            payload: payload.clone(),
        }
        .execute(&test_context(&replay))
        .await
        .unwrap_err();
        assert_eq!(error.code, expected);
        assert_eq!(error.status, Some(status));
    }

    let denied = json!({"$status": 403, "body": {"description": "insufficient token scope"}});
    let item = requested(
        "GET",
        "https://api.bgm.tv/v0/users/test/collections/8",
        Value::Null,
        true,
    );
    let list = requested(
        "GET",
        "https://api.bgm.tv/v0/users/test/collections?limit=50&offset=0&subject_type=4",
        Value::Null,
        true,
    );
    let replay = Replay {
        steps: Mutex::new(VecDeque::from([
            (item.clone(), denied.clone()),
            (list, denied),
            (item, json!({"$status": 404})),
        ])),
    };
    let ctx = test_context(&replay);
    let single = Action::Collection {
        username: "test".into(),
        id: "8".into(),
    };
    for action in [
        single.clone(),
        Action::Collections {
            username: "test".into(),
        },
    ] {
        let error = action.execute(&ctx).await.unwrap_err();
        assert_eq!(error.code, "bgm_collection_read_scope_required");
        assert_eq!(error.status, Some(403));
    }
    assert_eq!(single.execute(&ctx).await.unwrap(), Value::Null);
}

fn kun_steam_request(ids: &[u32], authenticated: bool) -> Value {
    let refs = ids
        .iter()
        .map(|id| format!("steam%3A{id}"))
        .collect::<Vec<_>>()
        .join("%2C");
    requested(
        "GET",
        &format!(
            "https://api.nextmoe.dev/v2/catalog/works?fields=medium%2Crefs&include=refs&nsfw=true&refs={refs}"
        ),
        Value::Null,
        authenticated,
    )
}

#[tokio::test]
async fn kun_steam_keeps_distinct_candidates_for_requested_apps_in_batches_of_100() {
    let ids: Vec<u32> = (1..=101).collect();
    let replay = Replay {
        steps: Mutex::new(VecDeque::from([
            (
                kun_steam_request(&ids[..100], false),
                json!({"items":[
            {"id":"12","medium":"galgame","refs":[
                {"source":"steam","external_id":"3"},{"source":"steam","external_id":"2"},
                {"source":"steam","external_id":"3"},{"source":"steam","external_id":"4"},
                {"source":"steam","external_id":"102"},{"source":"bangumi","external_id":"5"}]},
            {"id":"86","medium":"doujin_game","refs":[
                {"source":"steam","external_id":"1"},{"source":"steam","external_id":"4"}]},
            {"id":"87","medium":"manga","refs":[{"source":"steam","external_id":"6"}]}
        ],"missing":["steam:7"]}),
            ),
            (
                kun_steam_request(&[101], false),
                json!({"items":[
                    {"id":"90","medium":"galgame","refs":[{"source":"steam","external_id":"101"}]}
                ]}),
            ),
        ])),
    };
    let ctx = Context {
        token: None,
        ..test_context(&replay)
    };
    let matches = registry(Source::Kun).steam_ids(&ctx, &ids).await.unwrap();
    assert_eq!(
        json!(matches),
        json!({
            "1":{"ids":["86"],"incomplete":false},
            "2":{"ids":["12"],"incomplete":false},
            "3":{"ids":["12"],"incomplete":false},
            "4":{"ids":["12","86"],"incomplete":false},
            "101":{"ids":["90"],"incomplete":false}
        })
    );
}

#[tokio::test]
async fn steam_search_uses_the_selected_provider_and_falls_back_to_its_own_name_search() {
    let baseline: Value = serde_json::from_str(BASELINE).unwrap();
    let case = |source: &str, operation: &str| {
        let fixture = baseline["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["source"] == source && c["operation"] == operation)
            .unwrap();
        (
            fixture["requests"][0].clone(),
            fixture["responses"][0].clone(),
        )
    };
    let replay = Replay {
        steps: Mutex::new(VecDeque::from([
            (
                kun_steam_request(&[123], true),
                json!({"items":[{"id":"40","medium":"galgame",
            "refs":[{"source":"steam","external_id":"123"}]}]}),
            ),
            case("kun", "get"),
            (
                kun_steam_request(&[456], true),
                json!({"items":[],"missing":["steam:456"]}),
            ),
            case("kun", "search"),
            (kun_steam_request(&[789], true), json!({"$status":429})),
            case("kun", "search"),
        ])),
    };
    let ctx = test_context(&replay);
    let kun = registry(Source::Kun);
    let exact = kun
        .search_with_steam(&ctx, "Other", 3, Some(123))
        .await
        .unwrap();
    assert_eq!(exact[0].sources[0].external_id, "40");
    assert_eq!(json!(exact[0])["steam_match"], "exact");
    let by_name = kun
        .search_with_steam(&ctx, "Fixture", 3, Some(456))
        .await
        .unwrap();
    assert!(by_name[0].steam_match.is_none());
    assert_eq!(by_name[0].sources[0].data["name"], "Fixture");
    assert_eq!(
        kun.search_with_steam(&ctx, "Fixture", 3, Some(789))
            .await
            .unwrap_err()
            .status,
        Some(429)
    );
    kun.search_with_steam(&ctx, "Fixture", 3, None)
        .await
        .unwrap();
    assert!(
        registry(Source::Bgm)
            .steam_ids(&ctx, &[123])
            .await
            .unwrap()
            .is_empty()
    );
    assert!(replay.steps.lock().unwrap().is_empty());
}

#[tokio::test]
async fn nextmoe_aliases_stop_on_loops_and_ignore_ambiguous_references() {
    let request = |id| {
        requested(
            "GET",
            &format!(
                "https://api.nextmoe.dev/v2/catalog/works/{id}?fields=medium%2Crefs&include=refs&nsfw=true&spoiler=none"
            ),
            Value::Null,
            true,
        )
    };
    let merged = |id| json!({"$status": 404, "body": {"code": "ENTITY_MERGED", "object": "work", "current_id": id}});
    let replay = Replay {
        steps: Mutex::new(VecDeque::from([
            (request("1"), merged("2")),
            (
                request("2"),
                json!({"object": "work", "medium": "galgame", "id": "2", "refs": [
                    {"source": "bangumi", "external_id": "11"},
                    {"source": "bangumi", "external_id": "12"},
                    {"source": "vndb", "external_id": " V4 "},
                    {"source": "vndb", "external_id": "r34"}
                ]}),
            ),
            (request("1"), merged("2")),
            (request("2"), merged("1")),
        ])),
    };
    let context = Context {
        references_only: true,
        ..test_context(&replay)
    };
    let source = registry(Source::Kun);
    let result = source.get(&context, "1").await.unwrap();
    assert_eq!(
        json!(result),
        json!({"id_type": "kun", "sources": [
            {"source": "kun", "external_id": "2", "data": null},
            {"source": "vndb", "external_id": "v4", "data": null}
        ]})
    );
    let error = source.get(&context, "1").await.unwrap_err();
    assert_eq!(error.status, Some(404));
    assert!(replay.steps.lock().unwrap().is_empty());
}

#[tokio::test]
async fn nextmoe_account_updates_preserve_existing_fields_on_replace() {
    use super::providers::nextmoe_account::Action;
    let state = "https://api.nextmoe.dev/v2/me/work-states/40";
    let rating = "https://api.nextmoe.dev/v2/me/ratings/40";
    let replay = Replay {
        steps: Mutex::new(VecDeque::from([
            (
                requested("GET", state, Value::Null, true),
                json!({"completion": "all"}),
            ),
            (
                requested(
                    "PUT",
                    state,
                    json!({"state": "done", "completion": "all"}),
                    true,
                ),
                Value::Null,
            ),
            (
                requested("PUT", state, json!({"state": "wish"}), true),
                Value::Null,
            ),
            (
                requested("GET", rating, Value::Null, true),
                json!({"recommend": "yes", "aspect_scores": {"music": 8}}),
            ),
            (
                requested(
                    "PUT",
                    rating,
                    json!({
                        "overall": 7, "short_summary": "样本", "spoiler_level": "portion",
                        "recommend": "yes", "aspect_scores": {"music": 8},
                    }),
                    true,
                ),
                Value::Null,
            ),
        ])),
    };
    let context = test_context(&replay);
    for state in ["done", "wish"] {
        let action = Action::UpdateWorkState {
            id: "40".into(),
            state: state.into(),
        };
        assert_eq!(action.execute(&context).await.unwrap(), true);
    }
    let action = Action::UpdateRating {
        id: "40".into(),
        overall: 7.0,
        short_summary: "样本".into(),
        spoiler_level: "portion".into(),
    };
    assert_eq!(action.execute(&context).await.unwrap(), true);
    assert!(replay.steps.lock().unwrap().is_empty());
}

#[tokio::test]
async fn vndb_collection_import_accepts_legacy_nested_records_without_id() {
    use super::providers::vndb_account::Action;
    let request = requested(
        "POST",
        "https://api.vndb.org/kana/ulist",
        json!({
            "user": "u1", "fields": "id,vote,notes,labels{id,label},vn{id,titles{title,lang,main},aliases,image{url},released,rating,tags{name,rating,spoiler},description,developers{name},length_minutes}",
            "results": 100, "page": 1,
        }),
        true,
    );
    let response = json!({"more": false, "results": [
        {"id": "v1", "notes": "备注", "vote": 75, "vn": {
            "titles": [{"title": "Fixture", "main": true, "lang": "ja"}],
            "tags": [{"name": "No Sexual Content", "spoiler": 0, "rating": 1}],
        }},
        {"id": "v2"}
    ]});
    let replay = Replay {
        steps: Mutex::new(VecDeque::from([(request, response)])),
    };
    let result = Action::ImportCollections {
        user_id: "u1".into(),
    }
    .execute(&test_context(&replay))
    .await
    .unwrap();
    assert_eq!(
        result,
        json!([{
            "id": "v1", "notes": "备注", "vote": 75, "labels": [],
            "metadata": {"id_type": "vndb", "sources": [{
                "source": "vndb", "external_id": "v1", "data": {
                    "name": "Fixture", "name_cn": "", "all_titles": ["Fixture"],
                    "aliases": [], "tags": ["No Sexual Content"],
                    "score": null, "average_hours": null, "nsfw": false
                }
            }]}
        }])
    );
    assert!(replay.steps.lock().unwrap().is_empty());
}
