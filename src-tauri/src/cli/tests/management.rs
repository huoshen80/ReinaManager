use crate::cli::dispatch::execute;
use crate::database::repository::games_repository::GamesRepository;
use crate::database::repository::games_repository::tests::setup_database;
use reinacli::Request;
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serde_json::{Value, json};

async fn fixture() -> DatabaseConnection {
    let db = setup_database().await;
    db.execute_unprepared(
        r#"
        PRAGMA foreign_keys = ON;
        CREATE TABLE collections (
            id INTEGER PRIMARY KEY, name TEXT NOT NULL,
            parent_id INTEGER REFERENCES collections(id) ON DELETE CASCADE,
            sort_order INTEGER NOT NULL DEFAULT 0,
            icon TEXT, created_at INTEGER, updated_at INTEGER
        );
        CREATE TABLE game_collection_link (
            id INTEGER PRIMARY KEY,
            game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
            collection_id INTEGER NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
            sort_order INTEGER NOT NULL, created_at INTEGER,
            UNIQUE(game_id, collection_id)
        );
        INSERT INTO collections(id, name, parent_id) VALUES
            (1, '分组一', NULL), (2, '分组二', NULL),
            (3, '分类一', 1), (4, '分类二', 2);
        "#,
    )
    .await
    .unwrap();
    db
}

async fn create_game(db: &DatabaseConnection, name: &str) -> i32 {
    execute(
        db,
        Request::GameCreate {
            game: json!({"custom_data": {"name": name}}),
        },
    )
    .await
    .unwrap()["id"]
        .as_i64()
        .unwrap() as i32
}

async fn members(db: &DatabaseConnection, id: i32) -> Value {
    execute(db, Request::CollectionGames { id }).await.unwrap()
}

#[tokio::test]
async fn source_writes_reject_unknown_keys_before_any_write() {
    let db = fixture().await;
    let valid = json!({"id_type":"vndb","sources":[
        {"source":"vndb","external_id":"v4","data":{"name":"原作品"}}
    ]});
    let typo = json!({"source":"vndb","externalId":"v5","data":{"name":"误写"}});
    let invalid = json!({"id_type":"vndb","sources":[typo]});
    for request in [
        Request::GameCreate {
            game: invalid.clone(),
        },
        Request::GamesImport {
            games: json!([valid, invalid]),
        },
    ] {
        assert!(
            execute(&db, request)
                .await
                .unwrap_err()
                .contains("externalId")
        );
    }
    assert_eq!(GamesRepository::count(&db).await.unwrap(), 0);

    let created = execute(&db, Request::GameCreate { game: valid })
        .await
        .unwrap();
    let id = created["id"].as_i64().unwrap() as i32;
    for record in [
        typo,
        json!({"source":"vndb","external_id":"  ","data":{"name":"误写"}}),
    ] {
        let updates = json!({"clear":3,"upsert_sources":[record]});
        assert!(
            execute(&db, Request::GameUpdate { id, updates })
                .await
                .is_err()
        );
        assert_eq!(
            execute(&db, Request::GameGet { id }).await.unwrap(),
            created
        );
    }
}

#[tokio::test]
async fn source_patches_distinguish_omitted_id_unlink_and_replacement() {
    let db = fixture().await;
    let created = execute(&db, Request::GameCreate {
        game: json!({"id_type":"vndb","sources":[
            {"source":"vndb","external_id":"v4","data":{"name":"旧资料","image":"https://example.com/a.png"}}
        ]}),
    }).await.unwrap();
    let id = created["id"].as_i64().unwrap() as i32;
    let data =
        json!({"name":"新资料","image":"https://example.com/a.png","private":{"externalId":42}});
    let saved = execute(
        &db,
        Request::GameUpdate {
            id,
            updates: json!({"date":"2025-01-01","upsert_sources":[{"source":"vndb","data":data}]}),
        },
    )
    .await
    .unwrap();
    assert_eq!(saved["sources"][0]["external_id"], "v4");
    assert_eq!(saved["sources"][0]["data"], data);
    assert!(created["cloud_covers"]["vndb"].is_string());
    assert_eq!(saved["cloud_covers"], created["cloud_covers"]);

    let unlinked = execute(
        &db,
        Request::GameUpdate {
            id,
            updates: json!({"upsert_sources":[{"source":"vndb","external_id":null}]}),
        },
    )
    .await
    .unwrap();
    assert!(unlinked["sources"][0]["external_id"].is_null());
    assert_eq!(unlinked["sources"][0]["data"], data);
    assert!(
        GamesRepository::get_source_bindings(&db, "vndb")
            .await
            .unwrap()
            .is_empty()
    );

    let replaced = execute(&db, Request::GameUpdate {
        id,
        updates: json!({"upsert_sources":[{"source":"vndb","external_id":"v5","data":{"name":"另一作品"}}]}),
    }).await.unwrap();
    assert_eq!(replaced["sources"][0]["external_id"], "v5");
    assert_eq!(replaced["sources"][0]["data"], json!({"name":"另一作品"}));
    assert_eq!(
        execute(&db, Request::GameGet { id }).await.unwrap(),
        replaced
    );
}

#[tokio::test]
async fn source_writes_reject_invalid_display_fields_before_any_write() {
    let db = fixture().await;
    let game = |data| {
        json!({
            "id_type": "bgm",
            "sources": [{"source": "bgm", "external_id": "1", "data": data}]
        })
    };
    for data in [
        json!([]),
        json!(42),
        json!({"name": 42}),
        json!({"developer": 42}),
        json!({"tags": "剧情"}),
        json!({"aliases": [42]}),
        json!({"nsfw": "false"}),
        json!({"score": "8.5"}),
        json!({"all_titles": {"name": "作品"}}),
    ] {
        assert!(
            execute(&db, Request::GameCreate { game: game(data) })
                .await
                .is_err()
        );
    }
    assert_eq!(GamesRepository::count(&db).await.unwrap(), 0);
    assert!(
        execute(
            &db,
            Request::GamesImport {
                games: json!([
                    game(json!({"name":"合法条目"})),
                    game(json!({"developer":42}))
                ]),
            }
        )
        .await
        .is_err()
    );
    assert_eq!(GamesRepository::count(&db).await.unwrap(), 0);

    let created = execute(
        &db,
        Request::GameCreate {
            game: game(json!({
                "name":"作品", "developer":"开发商", "tags":["剧情"],
                "aliases":["别名"], "all_titles":["原名"], "nsfw":false,
                "rank":1, "score":8.5, "average_hours":2, "summary":null,
                "private_field":{"upstream_id":123}
            })),
        },
    )
    .await
    .unwrap();
    let id = created["id"].as_i64().unwrap() as i32;
    assert_eq!(
        created["sources"][0]["data"]["private_field"],
        json!({"upstream_id":123})
    );
    assert!(
        execute(
            &db,
            Request::GameUpdate {
                id,
                updates: json!({
                    "custom_data":{"name":"不可保存"}, "clear":3,
                    "upsert_sources":[{"source":"bgm", "external_id":"1", "data":{"tags":[42]}}]
                }),
            }
        )
        .await
        .is_err()
    );
    assert_eq!(
        execute(&db, Request::GameGet { id }).await.unwrap(),
        created
    );
}

#[tokio::test]
async fn collection_updates_move_categories_and_preserve_two_level_hierarchy() {
    let db = fixture().await;
    db.execute_unprepared("UPDATE collections SET sort_order = 9, icon = 'star' WHERE id = 3")
        .await
        .unwrap();
    let first = create_game(&db, "作品一").await;
    let second = create_game(&db, "作品二").await;
    for (id, game_ids) in [(3, vec![second, first]), (4, vec![first])] {
        execute(&db, Request::CollectionSetGames { id, game_ids })
            .await
            .unwrap();
    }
    let moved = execute(
        &db,
        Request::CollectionUpdate {
            id: 3,
            updates: json!({"parent_id": 2}),
        },
    )
    .await
    .unwrap();
    assert_eq!(moved["parent_id"], 2);
    assert_eq!(moved["sort_order"], 9);
    assert_eq!(moved["icon"], "star");
    assert_eq!(moved["id"], 3);
    assert_eq!(members(&db, 3).await, json!([second, first]));
    assert_eq!(members(&db, 4).await, json!([first]));
    let groups = execute(
        &db,
        Request::CollectionsList {
            parent_id: None,
            sort: None,
            order: None,
        },
    )
    .await
    .unwrap();
    for (id, count) in [(1, 0), (2, 2)] {
        assert_eq!(
            groups
                .as_array()
                .unwrap()
                .iter()
                .find(|g| g["id"] == id)
                .unwrap()["game_count"],
            count
        );
    }
    let renamed = execute(
        &db,
        Request::CollectionRename {
            id: 3,
            name: "移动后的分类".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(renamed["name"], "移动后的分类");

    for (id, parent_id) in [
        (1, json!(2)),
        (3, json!(3)),
        (3, json!(4)),
        (3, json!(99)),
        (3, Value::Null),
    ] {
        assert!(
            execute(
                &db,
                Request::CollectionUpdate {
                    id,
                    updates: json!({"parent_id": parent_id, "name": "错误修改"}),
                }
            )
            .await
            .is_err()
        );
    }
    let retained = execute(&db, Request::CollectionGet { id: 3 })
        .await
        .unwrap();
    assert_eq!(retained["name"], "移动后的分类");
    assert_eq!(retained["parent_id"], 2);
    assert_eq!(retained["sort_order"], 9);
    assert_eq!(
        execute(&db, Request::CollectionGet { id: 1 })
            .await
            .unwrap()["parent_id"],
        Value::Null
    );
    execute(&db, Request::CollectionDelete { id: 1 })
        .await
        .unwrap();
    assert_eq!(members(&db, 3).await, json!([second, first]));
    assert_eq!(
        execute(&db, Request::CollectionGet { id: 3 })
            .await
            .unwrap(),
        retained
    );
}

#[tokio::test]
async fn collection_sort_order_patch_is_rejected_before_other_fields_are_written() {
    let db = fixture().await;
    let original = execute(&db, Request::CollectionGet { id: 3 })
        .await
        .unwrap();
    for updates in [
        json!({"sort_order": 5}),
        json!({"sort_order": null, "name": "不可保存"}),
        json!({"sort_order": 0, "parent_id": 2}),
    ] {
        let error = execute(&db, Request::CollectionUpdate { id: 3, updates })
            .await
            .unwrap_err();
        assert!(error.contains("sort_order"));
        assert_eq!(
            execute(&db, Request::CollectionGet { id: 3 })
                .await
                .unwrap(),
            original
        );
    }
}

#[tokio::test]
async fn reorder_requires_complete_members_and_never_changes_membership() {
    let db = fixture().await;
    let first = create_game(&db, "作品一").await;
    let second = create_game(&db, "作品二").await;
    let third = create_game(&db, "作品三").await;
    execute(
        &db,
        Request::CollectionSetGames {
            id: 3,
            game_ids: vec![first, second, third],
        },
    )
    .await
    .unwrap();
    execute(
        &db,
        Request::CollectionSetGames {
            id: 4,
            game_ids: vec![first],
        },
    )
    .await
    .unwrap();
    execute(
        &db,
        Request::CollectionReorder {
            id: 3,
            game_ids: vec![third, first, second],
        },
    )
    .await
    .unwrap();
    assert_eq!(members(&db, 3).await, json!([third, first, second]));

    for game_ids in [
        vec![third, first],
        vec![third, first, first],
        vec![third, first, 999],
    ] {
        assert!(
            execute(&db, Request::CollectionReorder { id: 3, game_ids })
                .await
                .is_err()
        );
        assert_eq!(members(&db, 3).await, json!([third, first, second]));
    }
    assert_eq!(members(&db, 4).await, json!([first]));
}

#[tokio::test]
async fn shared_collection_rules_reject_invalid_batches_before_changing_membership() {
    use crate::database::service;

    let db = fixture().await;
    let game = create_game(&db, "作品").await;
    service::set_game_collections_data(&db, game, vec![3, 3])
        .await
        .unwrap();
    // 即使不经 CLI 分发，混入根分组也不能替换掉已有分类。
    assert!(
        service::set_game_collections_data(&db, game, vec![4, 1])
            .await
            .is_err()
    );
    assert!(
        service::add_collection_game_data(&db, vec![game], vec![4, 2])
            .await
            .is_err()
    );
    assert!(
        service::update_category_games_data(&db, vec![], 1)
            .await
            .is_err()
    );
    assert!(
        service::remove_collection_game_data(&db, vec![game, 999], 3)
            .await
            .is_err()
    );
    assert_eq!(
        service::get_game_collection_ids_data(&db, game)
            .await
            .unwrap(),
        vec![3]
    );
}

#[tokio::test]
async fn membership_replacement_clears_and_collection_delete_preserves_games() {
    let db = fixture().await;
    let first = create_game(&db, "作品一").await;
    let second = create_game(&db, "作品二").await;
    execute(
        &db,
        Request::CollectionSetGames {
            id: 3,
            game_ids: vec![first, second],
        },
    )
    .await
    .unwrap();
    execute(
        &db,
        Request::CollectionSetGames {
            id: 3,
            game_ids: vec![],
        },
    )
    .await
    .unwrap();
    assert_eq!(members(&db, 3).await, json!([]));

    execute(
        &db,
        Request::GameSetCollections {
            id: first,
            collection_ids: vec![3],
        },
    )
    .await
    .unwrap();
    execute(
        &db,
        Request::GameSetCollections {
            id: first,
            collection_ids: vec![4],
        },
    )
    .await
    .unwrap();
    assert_eq!(members(&db, 3).await, json!([]));
    assert_eq!(members(&db, 4).await, json!([first]));
    assert_eq!(
        execute(&db, Request::GameCollections { id: first })
            .await
            .unwrap(),
        json!([4])
    );
    assert!(
        execute(
            &db,
            Request::GameSetCollections {
                id: first,
                collection_ids: vec![1]
            }
        )
        .await
        .is_err()
    );
    assert_eq!(members(&db, 4).await, json!([first]));
    execute(
        &db,
        Request::GameSetCollections {
            id: first,
            collection_ids: vec![],
        },
    )
    .await
    .unwrap();
    assert_eq!(
        execute(&db, Request::GameCollections { id: first })
            .await
            .unwrap(),
        json!([])
    );

    execute(
        &db,
        Request::CollectionSetGames {
            id: 3,
            game_ids: vec![first, second],
        },
    )
    .await
    .unwrap();
    execute(
        &db,
        Request::CollectionSetGames {
            id: 4,
            game_ids: vec![first],
        },
    )
    .await
    .unwrap();
    let removed = execute(&db, Request::CollectionDelete { id: 1 })
        .await
        .unwrap();
    assert_eq!(removed["deleted"], 1);
    assert!(
        execute(&db, Request::CollectionGet { id: 3 })
            .await
            .is_err()
    );
    assert_eq!(members(&db, 4).await, json!([first]));
    assert_eq!(
        execute(&db, Request::GameCollections { id: first })
            .await
            .unwrap(),
        json!([4])
    );
    assert_eq!(
        execute(&db, Request::GameCollections { id: second })
            .await
            .unwrap(),
        json!([])
    );
    for id in [first, second] {
        assert_eq!(
            execute(&db, Request::GameGet { id }).await.unwrap()["id"],
            id
        );
    }
}

#[tokio::test]
async fn game_create_defaults_to_custom_and_wish() {
    let db = fixture().await;
    for key in ["autosave", "maxbackups"] {
        let game = json!({"custom_data":{"name":"新作品"}, (key):1});
        let error = execute(&db, Request::GameCreate { game })
            .await
            .unwrap_err();
        assert!(error.contains("games update"));
    }
    let created = execute(
        &db,
        Request::GameCreate {
            game: json!({"custom_data": {"name":"新作品"}}),
        },
    )
    .await
    .unwrap();
    assert_eq!(created["clear"], 1);
    assert_eq!(created["id_type"], "custom");
    assert_eq!(created["custom_data"]["name"], "新作品");
}
