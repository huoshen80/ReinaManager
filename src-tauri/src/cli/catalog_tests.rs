use super::*;
use crate::database::dto::UpsertGameSourceData;
use crate::database::repository::games_repository::tests::{insert_data, setup_database};
use crate::entity::custom_data::CustomData;

#[tokio::test]
async fn displayed_names_follow_primary_source_while_search_includes_other_sources() {
    let db = setup_database().await;
    let source_game = GamesRepository::insert(
        &db,
        insert_data(
            "vndb",
            None,
            vec![
                UpsertGameSourceData {
                    source: "vndb".into(),
                    external_id: Some("v1".into()),
                    data: Some(json!({"name":"Zulu"})),
                },
                UpsertGameSourceData {
                    source: "bgm".into(),
                    external_id: Some("1".into()),
                    data: Some(json!({"name_cn":"Alpha"})),
                },
            ],
        ),
    )
    .await
    .unwrap();
    let custom_game = GamesRepository::insert(
        &db,
        insert_data(
            "custom",
            Some(CustomData {
                name: Some("Beta".into()),
                ..Default::default()
            }),
            vec![],
        ),
    )
    .await
    .unwrap();
    let sorted = list_games(
        &db,
        None,
        0,
        0,
        GameListOptions {
            sort: Some("namesort".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(
        sorted["items"],
        json!([
            {"id": custom_game.id, "name": "Beta", "clear": 1},
            {"id": source_game.id, "name": "Zulu", "clear": 1},
        ])
    );
    let searched = list_games(&db, Some("Alpha".into()), 20, 0, GameListOptions::default())
        .await
        .unwrap();
    assert_eq!(searched["total"], 1);
    assert_eq!(searched["items"][0]["name"], "Zulu");
}

#[tokio::test]
async fn filters_combine_before_pagination_and_preserve_source_custom_semantics() {
    let db = setup_database().await;
    let first = GamesRepository::insert(
        &db,
        insert_data(
            "mixed",
            Some(CustomData {
                tags: Some(vec!["自定义".into()]),
                nsfw: Some(false),
                ..Default::default()
            }),
            vec![
                UpsertGameSourceData {
                    source: "bgm".into(),
                    external_id: Some("1".into()),
                    data: Some(
                        json!({"name":"First","tags":["剧情"],"nsfw":true,"summary":"SECRET"}),
                    ),
                },
                UpsertGameSourceData {
                    source: "vndb".into(),
                    external_id: Some("v1".into()),
                    data: Some(json!({"name":"First VN","tags":["Suspense"]})),
                },
            ],
        ),
    )
    .await
    .unwrap();
    let second = GamesRepository::insert(
        &db,
        insert_data(
            "custom",
            Some(CustomData {
                name: Some("Second".into()),
                tags: Some(vec!["剧情".into()]),
                nsfw: Some(false),
                ..Default::default()
            }),
            vec![],
        ),
    )
    .await
    .unwrap();
    let third = GamesRepository::insert(
        &db,
        insert_data(
            "custom",
            Some(CustomData {
                name: Some("Third".into()),
                tags: Some(vec!["剧情".into(), "Suspense".into(), "自定义".into()]),
                nsfw: Some(false),
                ..Default::default()
            }),
            vec![],
        ),
    )
    .await
    .unwrap();
    db.execute_unprepared(&format!("UPDATE games SET clear = NULL WHERE id = {}; UPDATE games SET clear = 3 WHERE id = {}; UPDATE games SET clear = 2 WHERE id = {}", first.id, second.id, third.id)).await.unwrap();
    let filtered = list_games(
        &db,
        None,
        1,
        0,
        GameListOptions {
            statuses: vec![1, 3],
            tags: vec!["剧情".into(), " suspense ".into(), "自定义".into()],
            nsfw: Some(false),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(filtered["total"], 1);
    assert_eq!(filtered["items"][0]["id"], first.id);
    assert!(filtered["next_offset"].is_null());
    assert!(!filtered.to_string().contains("SECRET"));
    let page = list_games(
        &db,
        None,
        1,
        0,
        GameListOptions {
            statuses: vec![1, 3],
            order: Some("desc".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(page["total"], 2);
    assert_eq!(page["items"][0]["id"], second.id);
    assert_eq!(page["next_offset"], 1);
    for options in [
        GameListOptions {
            statuses: vec![6],
            ..Default::default()
        },
        GameListOptions {
            tags: vec![" ".into()],
            ..Default::default()
        },
        GameListOptions {
            sort: Some("manual".into()),
            ..Default::default()
        },
    ] {
        assert!(list_games(&db, None, 20, 0, options).await.is_err());
    }
}

#[tokio::test]
async fn collection_scopes_and_manual_sort_do_not_change_members() {
    let db = setup_database().await;
    let first = GamesRepository::insert(&db, insert_data("custom", None, vec![]))
        .await
        .unwrap();
    let second = GamesRepository::insert(&db, insert_data("custom", None, vec![]))
        .await
        .unwrap();
    let third = GamesRepository::insert(&db, insert_data("custom", None, vec![]))
        .await
        .unwrap();
    db.execute_unprepared(&format!(r#"
        CREATE TABLE collections (id INTEGER PRIMARY KEY, name TEXT NOT NULL, parent_id INTEGER, sort_order INTEGER NOT NULL, icon TEXT, created_at INTEGER, updated_at INTEGER);
        CREATE TABLE game_collection_link (id INTEGER PRIMARY KEY, game_id INTEGER NOT NULL, collection_id INTEGER NOT NULL, sort_order INTEGER NOT NULL, created_at INTEGER);
        INSERT INTO collections VALUES (1,'group',NULL,0,NULL,NULL,NULL),(2,'category',1,0,NULL,NULL,NULL),(3,'other',1,1,NULL,NULL,NULL);
        INSERT INTO game_collection_link VALUES (1,{},2,10,NULL),(2,{},2,0,NULL),(3,{},3,0,NULL);
    "#, first.id, second.id, third.id)).await.unwrap();
    let category = list_games(
        &db,
        None,
        0,
        0,
        GameListOptions {
            collection_id: Some(2),
            sort: Some("manual".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(category["total"], 2);
    assert_eq!(category["items"][0]["id"], second.id);
    assert_eq!(category["items"][1]["id"], first.id);
    let group = list_games(
        &db,
        None,
        0,
        0,
        GameListOptions {
            group_id: Some(1),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(group["total"], 3);
    for options in [
        GameListOptions {
            collection_id: Some(1),
            ..Default::default()
        },
        GameListOptions {
            group_id: Some(2),
            ..Default::default()
        },
        GameListOptions {
            collection_id: Some(99),
            ..Default::default()
        },
    ] {
        assert!(list_games(&db, None, 20, 0, options).await.is_err());
    }
    assert_eq!(
        service::get_collection_game_data(&db, 2).await.unwrap(),
        vec![second.id, first.id]
    );
}
