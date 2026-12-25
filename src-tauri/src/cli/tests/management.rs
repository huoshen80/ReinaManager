use crate::cli::dispatch::execute;
use crate::database::repository::games_repository::GamesRepository;
use crate::database::repository::games_repository::tests::setup_database;
use reinacli::Request;
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serde_json::{Value, json};
use uuid::Uuid;

const ROOT_A: Uuid = uuid::uuid!("01900000-0000-7000-8000-000000000001");
const ROOT_B: Uuid = uuid::uuid!("01900000-0000-7000-8000-000000000002");
const CAT_A: Uuid = uuid::uuid!("01900000-0000-7000-8000-000000000003");
const CAT_B: Uuid = uuid::uuid!("01900000-0000-7000-8000-000000000004");

#[tokio::test]
async fn upgraded_library_keeps_collections_and_archives_after_reopen() {
    use migration::{Migrator, MigratorTrait};
    use sea_orm::Database;
    let root = crate::game::cover::assets::tests::temporary_root().join("旧库 测试");
    std::fs::create_dir_all(&root).unwrap();
    let url = url::Url::from_file_path(root.join("library.db")).unwrap();
    let connection = format!("sqlite:{}?mode=rwc", url.path());
    let db = Database::connect(&connection).await.unwrap();
    Migrator::up(&db, Some(23)).await.unwrap();
    db.execute_unprepared(
        r#"
        INSERT INTO games(id,id_type,created_at,custom_data) VALUES
          (63,'custom',10,'{"name":"甲"}'), (129,'custom',20,'{"name":"乙"}');
        INSERT INTO collections(id,name,parent_id,sort_order) VALUES
          (5,'收藏',NULL,0),(9,'分类',5,0),(10,'交叉分类',5,1);
        INSERT INTO game_collection_link(game_id,collection_id,sort_order) VALUES
          (63,9,1),(129,9,0),(63,10,0);
        INSERT INTO savedata(game_id,file,backup_time,file_size)
          VALUES(63,'savedata_63_20251219_054132.7z',122,99),
                (63,'../other.7z',122,99),
                (129,'savedata_v2_129_20251219_054139.7z',123,99),
                (63,'savedata_63_20251219_054139.7z',123,99);
    "#,
    )
    .await
    .unwrap();
    let backups = root.join("backups");
    std::fs::create_dir_all(backups.join("game_63")).unwrap();
    std::fs::write(
        backups.join("game_63/savedata_63_20251219_054139.7z"),
        [42; 99],
    )
    .unwrap();
    db.execute_raw(sea_orm::Statement::from_sql_and_values(
        sea_orm::DbBackend::Sqlite,
        "INSERT INTO user(id,save_root_path) VALUES(1,?)",
        [backups.to_string_lossy().to_string().into()],
    ))
    .await
    .unwrap();
    migration::migrate_database(&db, "0.36.1", |snapshot| async { Ok(snapshot) })
        .await
        .unwrap();
    let plan = migration::savedata_migration_path(&db).await.unwrap();
    assert!(plan.is_file());
    let blocked = backups.join("game_129");
    std::fs::write(&blocked, b"occupied").unwrap();
    // 模拟数据库提交成功后、文件迁移开始前退出。
    db.close().await.unwrap();
    let db = Database::connect(&connection).await.unwrap();
    migration::migrate_database(&db, "0.36.1", |_| async {
        panic!("重启不应再次备份")
    })
    .await
    .unwrap();
    crate::utils::legacy_migration::m20261201_000003_migrate_savedata(&db)
        .await
        .unwrap();
    assert!(!backups.join("game_63").exists());
    assert_eq!(std::fs::read(&blocked).unwrap(), b"occupied");
    assert!(!plan.exists());
    // 单项失败只记日志，后续启动不能再认领旧编号目录下的文件。
    std::fs::remove_file(&blocked).unwrap();
    std::fs::create_dir(&blocked).unwrap();
    let late = blocked.join("savedata_v2_129_20251219_054139.7z");
    std::fs::write(&late, [88; 99]).unwrap();
    crate::utils::legacy_migration::m20261201_000003_migrate_savedata(&db)
        .await
        .unwrap();
    assert_eq!(std::fs::read(&late).unwrap(), [88; 99]);
    assert!(db.query_one_raw(sea_orm::Statement::from_string(sea_orm::DbBackend::Sqlite,
        "SELECT name FROM sqlite_master WHERE name='savedata' UNION ALL SELECT name FROM sqlite_temp_master WHERE name IN ('legacy_savedata','uuid_map')")).await.unwrap().is_none());
    let list = |parent_id| Request::CollectionsList {
        parent_id,
        sort: None,
        order: None,
    };
    let roots = execute(&db, list(None)).await.unwrap();
    assert_eq!(roots[0]["game_count"], 2);
    let group = reinacli::identity::parse(roots[0]["id"].as_str().unwrap()).unwrap();
    db.close().await.unwrap();
    let db = Database::connect(&connection).await.unwrap();
    Migrator::up(&db, None).await.unwrap();
    assert_eq!(execute(&db, list(None)).await.unwrap(), roots);
    let categories = execute(&db, list(Some(group))).await.unwrap();
    let category = categories
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "分类")
        .unwrap();
    let id = reinacli::identity::parse(category["id"].as_str().unwrap()).unwrap();
    assert_eq!(
        execute(&db, Request::CollectionGet { id }).await.unwrap()["parent_id"],
        json!(group)
    );
    assert_eq!(
        execute(&db, Request::CollectionGet { id: group })
            .await
            .unwrap()["parent_id"],
        Value::Null
    );
    let ids = members(&db, id).await;
    let page = execute(
        &db,
        Request::GamesList {
            query: None,
            limit: 20,
            offset: 0,
            options: Default::default(),
        },
    )
    .await
    .unwrap();
    let games = &page["items"];
    assert_eq!(games[0]["name"], "甲");
    assert_eq!(games[1]["name"], "乙");
    assert_eq!(ids, json!([games[1]["id"], games[0]["id"]]));
    let game_id = reinacli::identity::parse(games[0]["id"].as_str().unwrap()).unwrap();
    let backups = execute(&db, Request::Savedata { game_id }).await.unwrap();
    assert_eq!(backups["records"][0]["file"], "v1_20251219_054139Z.7z");
    assert_eq!(backups["count"], 1);
    assert_eq!(backups["records"][0]["backup_time"], 1766122899);
    assert_eq!(backups["records"][0]["format_version"], 1);
    assert_eq!(backups["records"][0]["game_id"], json!(game_id));
    db.close().await.unwrap();
    std::fs::remove_dir_all(root.parent().unwrap()).unwrap();
}

async fn fixture() -> DatabaseConnection {
    let db = setup_database().await;
    db.execute_unprepared(&format!(
        r#"
        PRAGMA foreign_keys = ON;
        INSERT INTO collections(id, name, parent_id) VALUES
            ('{ROOT_A}', '分组一', NULL), ('{ROOT_B}', '分组二', NULL),
            ('{CAT_A}', '分类一', '{ROOT_A}'), ('{CAT_B}', '分类二', '{ROOT_B}');
        "#,
    ))
    .await
    .unwrap();
    db
}

async fn create_game(db: &DatabaseConnection, name: &str) -> Uuid {
    execute(
        db,
        Request::GameCreate {
            game: json!({"custom_data": {"name": name}}),
        },
    )
    .await
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap()
}

async fn members(db: &DatabaseConnection, id: Uuid) -> Value {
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
    let id = created["id"].as_str().unwrap().parse::<Uuid>().unwrap();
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
async fn import_returns_only_receipts_and_unbound_sources_never_replace_snapshots() {
    let db = fixture().await;
    let valid = json!({"source":"vndb","external_id":"v4","data":{"name":"原作品"}});
    let missing = json!({"source":"vndb","data":{"name":"无绑定"}});
    let result = execute(
        &db,
        Request::GamesImport {
            games: json!([
                {"id_type":"vndb","sources":[valid]},
                {"id_type":"vndb","sources":[missing]}
            ]),
        },
    )
    .await
    .unwrap();
    assert_eq!(result["total"], 2);
    assert_eq!(result["success"], 1);
    assert_eq!(result["failed"], 1);
    assert_eq!(result["errors"][0]["index"], 1);
    assert!(
        result["errors"][0]["message"]
            .as_str()
            .unwrap()
            .contains("external_id")
    );
    assert!(result.get("games").is_none());
    let id = result["ids"][0].as_str().unwrap().parse::<Uuid>().unwrap();
    for record in [
        missing,
        json!({"source":"vndb","external_id":null}),
        json!({"source":"vndb","external_id":null,"data":{"name":"覆盖"}}),
        json!({"source":"vndb","external_id":"  ","data":{"name":"覆盖"}}),
    ] {
        let updates = json!({"clear":3,"upsert_sources":[record]});
        assert!(
            execute(&db, Request::GameUpdate { id, updates })
                .await
                .is_err()
        );
    }
    let saved = execute(&db, Request::GameGet { id }).await.unwrap();
    assert_eq!(saved["sources"][0], valid);
    assert_eq!(saved["clear"], 1);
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
    let id = created["id"].as_str().unwrap().parse::<Uuid>().unwrap();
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
    db.execute_unprepared("UPDATE collections SET sort_order = 9, icon = 'star' WHERE id = '01900000-0000-7000-8000-000000000003'")
        .await
        .unwrap();
    let first = create_game(&db, "作品一").await;
    let second = create_game(&db, "作品二").await;
    for (id, game_ids) in [(CAT_A, vec![second, first]), (CAT_B, vec![first])] {
        execute(&db, Request::CollectionSetGames { id, game_ids })
            .await
            .unwrap();
    }
    let moved = execute(
        &db,
        Request::CollectionUpdate {
            id: CAT_A,
            updates: json!({"parent_id": ROOT_B}),
        },
    )
    .await
    .unwrap();
    assert_eq!(moved["parent_id"], json!(ROOT_B));
    assert_eq!(moved["sort_order"], 9);
    assert_eq!(moved["icon"], "star");
    assert_eq!(moved["id"], json!(CAT_A));
    assert_eq!(members(&db, CAT_A).await, json!([second, first]));
    assert_eq!(members(&db, CAT_B).await, json!([first]));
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
    for (id, count) in [(ROOT_A, 0), (ROOT_B, 2)] {
        assert_eq!(
            groups
                .as_array()
                .unwrap()
                .iter()
                .find(|g| g["id"] == json!(id))
                .unwrap()["game_count"],
            count
        );
    }
    let renamed = execute(
        &db,
        Request::CollectionRename {
            id: CAT_A,
            name: "移动后的分类".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(renamed["name"], "移动后的分类");

    for (id, parent_id) in [
        (ROOT_A, json!(ROOT_B)),
        (CAT_A, json!(CAT_A)),
        (CAT_A, json!(CAT_B)),
        (CAT_A, json!(Uuid::now_v7())),
        (CAT_A, Value::Null),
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
    let retained = execute(&db, Request::CollectionGet { id: CAT_A })
        .await
        .unwrap();
    assert_eq!(retained["name"], "移动后的分类");
    assert_eq!(retained["parent_id"], json!(ROOT_B));
    assert_eq!(retained["sort_order"], 9);
    assert_eq!(
        execute(&db, Request::CollectionGet { id: ROOT_A })
            .await
            .unwrap()["parent_id"],
        Value::Null
    );
    execute(&db, Request::CollectionDelete { id: ROOT_A })
        .await
        .unwrap();
    assert_eq!(members(&db, CAT_A).await, json!([second, first]));
    assert_eq!(
        execute(&db, Request::CollectionGet { id: CAT_A })
            .await
            .unwrap(),
        retained
    );
}

#[tokio::test]
async fn collection_sort_order_patch_is_rejected_before_other_fields_are_written() {
    let db = fixture().await;
    let original = execute(&db, Request::CollectionGet { id: CAT_A })
        .await
        .unwrap();
    for updates in [
        json!({"sort_order": 5}),
        json!({"sort_order": null, "name": "不可保存"}),
        json!({"sort_order": 0, "parent_id": ROOT_B}),
    ] {
        let error = execute(&db, Request::CollectionUpdate { id: CAT_A, updates })
            .await
            .unwrap_err();
        assert!(error.contains("sort_order"));
        assert_eq!(
            execute(&db, Request::CollectionGet { id: CAT_A })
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
            id: CAT_A,
            game_ids: vec![first, second, third],
        },
    )
    .await
    .unwrap();
    execute(
        &db,
        Request::CollectionSetGames {
            id: CAT_B,
            game_ids: vec![first],
        },
    )
    .await
    .unwrap();
    execute(
        &db,
        Request::CollectionReorder {
            id: CAT_A,
            game_ids: vec![third, first, second],
        },
    )
    .await
    .unwrap();
    assert_eq!(members(&db, CAT_A).await, json!([third, first, second]));

    for game_ids in [
        vec![third, first],
        vec![third, first, first],
        vec![third, first, Uuid::now_v7()],
    ] {
        assert!(
            execute(
                &db,
                Request::CollectionReorder {
                    id: CAT_A,
                    game_ids
                }
            )
            .await
            .is_err()
        );
        assert_eq!(members(&db, CAT_A).await, json!([third, first, second]));
    }
    assert_eq!(members(&db, CAT_B).await, json!([first]));
}

#[tokio::test]
async fn shared_collection_rules_reject_invalid_batches_before_changing_membership() {
    use crate::database::service;

    let db = fixture().await;
    let game = create_game(&db, "作品").await;
    service::set_game_collections_data(&db, game, vec![CAT_A, CAT_A])
        .await
        .unwrap();
    // 即使不经 CLI 分发，混入根分组也不能替换掉已有分类。
    assert!(
        service::set_game_collections_data(&db, game, vec![CAT_B, ROOT_A])
            .await
            .is_err()
    );
    assert!(
        service::add_collection_game_data(&db, vec![game], vec![CAT_B, ROOT_B])
            .await
            .is_err()
    );
    assert!(
        service::update_category_games_data(&db, vec![], ROOT_A)
            .await
            .is_err()
    );
    assert!(
        service::remove_collection_game_data(&db, vec![game, Uuid::now_v7()], CAT_A)
            .await
            .is_err()
    );
    assert_eq!(
        service::get_game_collection_ids_data(&db, game)
            .await
            .unwrap(),
        vec![CAT_A]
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
            id: CAT_A,
            game_ids: vec![first, second],
        },
    )
    .await
    .unwrap();
    execute(
        &db,
        Request::CollectionSetGames {
            id: CAT_A,
            game_ids: vec![],
        },
    )
    .await
    .unwrap();
    assert_eq!(members(&db, CAT_A).await, json!([]));

    execute(
        &db,
        Request::GameSetCollections {
            id: first,
            collection_ids: vec![CAT_A],
        },
    )
    .await
    .unwrap();
    execute(
        &db,
        Request::GameSetCollections {
            id: first,
            collection_ids: vec![CAT_B],
        },
    )
    .await
    .unwrap();
    assert_eq!(members(&db, CAT_A).await, json!([]));
    assert_eq!(members(&db, CAT_B).await, json!([first]));
    assert_eq!(
        execute(&db, Request::GameCollections { id: first })
            .await
            .unwrap(),
        json!([CAT_B])
    );
    assert!(
        execute(
            &db,
            Request::GameSetCollections {
                id: first,
                collection_ids: vec![ROOT_A]
            }
        )
        .await
        .is_err()
    );
    assert_eq!(members(&db, CAT_B).await, json!([first]));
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
            id: CAT_A,
            game_ids: vec![first, second],
        },
    )
    .await
    .unwrap();
    execute(
        &db,
        Request::CollectionSetGames {
            id: CAT_B,
            game_ids: vec![first],
        },
    )
    .await
    .unwrap();
    let removed = execute(&db, Request::CollectionDelete { id: ROOT_A })
        .await
        .unwrap();
    assert_eq!(removed["deleted"], 1);
    assert!(
        execute(&db, Request::CollectionGet { id: CAT_A })
            .await
            .is_err()
    );
    assert_eq!(members(&db, CAT_B).await, json!([first]));
    assert_eq!(
        execute(&db, Request::GameCollections { id: first })
            .await
            .unwrap(),
        json!([CAT_B])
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
            json!(id)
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
