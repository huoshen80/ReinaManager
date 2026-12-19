use crate::cli::dispatch::execute;
use crate::database::dto::UpsertGameSourceData;
use crate::database::repository::games_repository::{
    GamesRepository,
    tests::{insert_data, setup_database},
};
use crate::entity::custom_data::CustomData;
use reinacli::Request;
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serde_json::json;

#[tokio::test]
async fn profile_patch_preserves_unprovided_personal_fields_and_sources() {
    let db = setup_database().await;
    let game = GamesRepository::insert(
        &db,
        insert_data(
            "custom",
            Some(CustomData {
                name: Some("旧名称".into()),
                tags: Some(vec!["保留标签".into()]),
                user_rating: Some(8.5),
                user_review: Some("个人评价".into()),
                nsfw: Some(true),
                ..Default::default()
            }),
            vec![UpsertGameSourceData {
                source: "bgm".into(),
                external_id: Some(Some("1".into())),
                data: Some(json!({"name":"来源名称"})),
            }],
        ),
    )
    .await
    .unwrap();
    let result = execute(
        &db,
        Request::GameUpdate {
            id: game.id,
            updates: json!({
                "custom_data": {"name": "新名称", "aliases": ["别名"]}, "clear": 3
            }),
        },
    )
    .await
    .unwrap();
    assert_eq!(result["display"]["tags"], json!(["保留标签"]));
    assert_eq!(result["display"]["aliases"], json!(["别名"]));
    assert_eq!(result["display"]["nsfw"], true);
    assert_eq!(result["custom_data"]["name"], "新名称");
    assert_eq!(result["custom_data"]["tags"], json!(["保留标签"]));
    assert_eq!(result["custom_data"]["user_rating"], 8.5);
    assert_eq!(result["custom_data"]["user_review"], "个人评价");
    assert_eq!(result["custom_data"]["nsfw"], true);
    assert_eq!(result["clear"], 3);
    assert_eq!(
        result["sources"],
        serde_json::to_value(&game.sources).unwrap()
    );
    let cleared = execute(
        &db,
        Request::GameUpdate {
            id: game.id,
            updates: json!({"custom_data": {"name": null, "user_rating":9.0, "nsfw":false}}),
        },
    )
    .await
    .unwrap();
    assert_eq!(cleared["display"]["nsfw"], false);
    assert_eq!(cleared["display"]["aliases"], json!(["别名"]));
    assert!(cleared["custom_data"]["name"].is_null());
    assert_eq!(cleared["custom_data"]["aliases"], json!(["别名"]));
    assert_eq!(cleared["custom_data"]["tags"], json!(["保留标签"]));
    assert_eq!(cleared["custom_data"]["user_review"], "个人评价");
    assert_eq!(cleared["custom_data"]["user_rating"], 9.0);
    assert_eq!(cleared["custom_data"]["nsfw"], false);
    assert_eq!(cleared["sources"], result["sources"]);
    assert_eq!(cleared["clear"], 3);
}

#[tokio::test]
async fn empty_source_lists_do_not_cancel_explicit_profile_changes() {
    let db = setup_database().await;
    let game = GamesRepository::insert(
        &db,
        insert_data(
            "custom",
            Some(CustomData {
                tags: Some(vec!["待移除".into()]),
                ..Default::default()
            }),
            vec![],
        ),
    )
    .await
    .unwrap();
    for (updates, expected) in [
        (json!({"clear":2, "upsert_sources":[]}), json!(2)),
        (json!({"clear":null}), json!(null)),
    ] {
        let saved = execute(
            &db,
            Request::GameUpdate {
                id: game.id,
                updates,
            },
        )
        .await
        .unwrap();
        assert_eq!(saved["clear"], expected);
    }
    let saved = execute(
        &db,
        Request::GameUpdate {
            id: game.id,
            updates: json!({"custom_data":{"tags":[]}}),
        },
    )
    .await
    .unwrap();
    assert_eq!(saved["custom_data"]["tags"], json!([]));
}

#[tokio::test]
async fn rejected_updates_do_not_write_any_fields() {
    let db = setup_database().await;
    let game = GamesRepository::insert(&db, insert_data("custom", None, vec![]))
        .await
        .unwrap();
    // 避免同一秒内的错误写入与初始时间戳相同。
    db.execute_unprepared("UPDATE games SET updated_at = 1")
        .await
        .unwrap();
    for updates in [
        json!({}),
        json!({"upsert_sources":[]}),
        json!({"remove_sources":[]}),
        json!({"remove_sources":["  "],"upsert_sources":[]}),
        json!({"refresh_source_covers":true}),
        json!({"tag_origins":[{"source":null,"name":"原生"}]}),
        json!({"tag_refs":[{"source":"bgm","external_id":"1","data":null}]}),
        json!({"id_type":null,"launch_type":null}),
        json!({"custom_data": null}),
        json!({"custom_data": {"name":"不应保存", "user_rating": 11}}),
        json!({"clear": 6, "custom_data": {"name":"不应保存"}}),
        json!({"autosave": 2}),
        json!({"magpie": -1}),
        json!({"le_launch": 3}),
        json!({"maxbackups": 0, "clear": 3}),
        json!({"maxbackups": -1, "clear": 3}),
        json!({"sources": []}),
        json!({"custom_data": {"aliases": [42]}}),
        json!({"executable": "../wrong.exe"}),
    ] {
        assert!(
            execute(
                &db,
                Request::GameUpdate {
                    id: game.id,
                    updates
                }
            )
            .await
            .is_err()
        );
        let current = GamesRepository::find_by_id(&db, game.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(current.custom_data, None);
        assert_eq!(current.clear, game.clear);
        assert_eq!(current.updated_at, Some(1));
        assert_eq!(current.executable, None);
    }
}

#[tokio::test]
async fn catalog_search_is_unicode_aware_stable_and_excludes_private_details() {
    let db = setup_database().await;
    let first = GamesRepository::insert(&db, insert_data("bgm", None, vec![UpsertGameSourceData {
        source: "bgm".into(), external_id: Some(Some("1".into())),
        data: Some(json!({"name":"ÄSTER", "name_cn":"星之梦", "aliases":["夢の別名"], "summary":"SECRET"})),
    }])).await.unwrap();
    let second = GamesRepository::insert(
        &db,
        insert_data(
            "custom",
            Some(CustomData {
                name: Some("Äster another".into()),
                ..Default::default()
            }),
            vec![],
        ),
    )
    .await
    .unwrap();
    let page = execute(
        &db,
        Request::GamesList {
            options: Default::default(),
            query: Some("äster".into()),
            limit: 1,
            offset: 0,
        },
    )
    .await
    .unwrap();
    assert_eq!(page["total"], 2);
    assert_eq!(
        page["items"],
        json!([{"id":first.id,"name":"星之梦","clear":1}])
    );
    assert_eq!(page["next_offset"], 1);
    let next = execute(
        &db,
        Request::GamesList {
            options: Default::default(),
            query: Some("ÄSTER".into()),
            limit: 1,
            offset: 1,
        },
    )
    .await
    .unwrap();
    assert_eq!(next["items"][0]["id"], second.id);
    assert!(next["next_offset"].is_null());
    let aliases = execute(
        &db,
        Request::GamesList {
            options: Default::default(),
            query: Some("夢の別名".into()),
            limit: 20,
            offset: 0,
        },
    )
    .await
    .unwrap();
    assert_eq!(aliases["total"], 1);
    assert!(!page.to_string().contains("SECRET"));
    let all = execute(
        &db,
        Request::GamesList {
            options: Default::default(),
            query: Some("äster".into()),
            limit: 0,
            offset: 0,
        },
    )
    .await
    .unwrap();
    assert_eq!(all["items"].as_array().unwrap().len(), 2);
    assert_eq!(all["items"][1]["id"], second.id);
    assert!(all["next_offset"].is_null());
    assert!(
        execute(
            &db,
            Request::GamesList {
                options: Default::default(),
                query: None,
                limit: 0,
                offset: 1
            }
        )
        .await
        .is_err()
    );
}

async fn collection_fixture(db: &DatabaseConnection) {
    db.execute_unprepared(
        r#"
        CREATE TABLE collections (
            id INTEGER PRIMARY KEY, name TEXT NOT NULL,
            parent_id INTEGER REFERENCES collections(id), sort_order INTEGER NOT NULL DEFAULT 0,
            icon TEXT, created_at INTEGER, updated_at INTEGER
        );
        CREATE TABLE game_collection_link (
            id INTEGER PRIMARY KEY, game_id INTEGER NOT NULL REFERENCES games(id),
            collection_id INTEGER NOT NULL REFERENCES collections(id), sort_order INTEGER NOT NULL,
            created_at INTEGER, UNIQUE(game_id, collection_id)
        );
    "#,
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn collection_operations_validate_groups_and_preserve_other_memberships() {
    let db = setup_database().await;
    collection_fixture(&db).await;
    let game = GamesRepository::insert(&db, insert_data("custom", None, vec![]))
        .await
        .unwrap();
    let group = execute(
        &db,
        Request::CollectionCreate {
            name: "  分组  ".into(),
            parent_id: None,
        },
    )
    .await
    .unwrap();
    let group_id = group["id"].as_i64().unwrap() as i32;
    assert_eq!(group["name"], "分组");
    let mut categories = Vec::new();
    for name in ["分类一", "分类二"] {
        let category = execute(
            &db,
            Request::CollectionCreate {
                name: name.into(),
                parent_id: Some(group_id),
            },
        )
        .await
        .unwrap();
        categories.push(category["id"].as_i64().unwrap() as i32);
    }
    assert!(
        execute(
            &db,
            Request::CollectionCreate {
                name: "三级".into(),
                parent_id: Some(categories[0])
            }
        )
        .await
        .is_err()
    );
    assert!(
        execute(
            &db,
            Request::CollectionAdd {
                id: group_id,
                game_ids: vec![game.id]
            }
        )
        .await
        .is_err()
    );
    assert!(
        execute(
            &db,
            Request::CollectionAdd {
                id: categories[0],
                game_ids: vec![game.id, 999]
            }
        )
        .await
        .is_err()
    );
    assert_eq!(
        execute(&db, Request::CollectionGames { id: categories[0] })
            .await
            .unwrap(),
        json!([])
    );
    for id in &categories {
        execute(
            &db,
            Request::CollectionAdd {
                id: *id,
                game_ids: vec![game.id, game.id],
            },
        )
        .await
        .unwrap();
        assert_eq!(
            execute(&db, Request::CollectionGames { id: *id })
                .await
                .unwrap(),
            json!([game.id])
        );
    }
    execute(
        &db,
        Request::CollectionRemove {
            id: categories[0],
            game_ids: vec![game.id],
        },
    )
    .await
    .unwrap();
    assert_eq!(
        execute(&db, Request::CollectionGames { id: categories[0] })
            .await
            .unwrap(),
        json!([])
    );
    assert_eq!(
        execute(&db, Request::CollectionGames { id: categories[1] })
            .await
            .unwrap(),
        json!([game.id])
    );
    let roots = execute(
        &db,
        Request::CollectionsList {
            parent_id: None,
            sort: None,
            order: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(roots[0]["game_count"], 1);
}

#[tokio::test]
async fn session_mutations_update_summary_without_expanding_empty_gui_scope() {
    let db = crate::database::repository::game_stats_repository::tests::test_database().await;
    let add = Request::StatsAddSession {
        game_id: 1,
        start_time: 1_735_732_800,
        duration: 42,
    };
    assert_eq!(add.change(), Some(reinacli::Change::Statistics));
    let added = execute(&db, add).await.unwrap();
    let session_id = added["session_id"].as_i64().unwrap() as i32;
    assert_eq!(
        execute(&db, Request::StatsSummary).await.unwrap()["total_playtime"],
        42
    );
    let recent = execute(
        &db,
        Request::StatsRecent {
            limit: 1,
            offset: 0,
        },
    )
    .await
    .unwrap();
    assert_eq!(recent[0]["session_id"], session_id);
    assert!(
        crate::database::service::get_recent_sessions_for_all_data(&db, Some(vec![]), 1, 0)
            .await
            .unwrap()
            .is_empty()
    );
    let distribution = execute(
        &db,
        Request::StatsDistribution {
            game_ids: vec![],
            start_date: "2024-12-31".into(),
            end_date: "2025-01-02".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(
        distribution["hourly"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap())
            .sum::<i64>(),
        42
    );
    let delete = Request::StatsDeleteSession { session_id };
    assert_eq!(delete.change(), Some(reinacli::Change::Statistics));
    assert_eq!(execute(&db, delete).await.unwrap()["game_id"], 1);
    assert_eq!(
        execute(&db, Request::StatsSummary).await.unwrap()["total_playtime"],
        0
    );
}
