use super::*;
use crate::database::dto::UpsertGameSourceData;
use crate::database::repository::games_repository::tests::{insert_data, setup_database};
use crate::entity::custom_data::CustomData;
use sea_orm::ConnectionTrait;
use serde_json::json;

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
                    data: Some(json!({"name":"Zulu","all_titles":["多语标题"]})),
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
        GameFilters {
            sort: GameSort::By(SortOption::Namesort),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(
        json!(sorted.items),
        json!([
            {"id": custom_game.id, "name": "Beta", "clear": 1},
            {"id": source_game.id, "name": "Zulu", "clear": 1},
        ])
    );
    let searched = list_games(&db, Some("Alpha".into()), 20, 0, GameFilters::default())
        .await
        .unwrap();
    assert_eq!(searched.total, 1);
    let translated = list_games(&db, Some("多语".into()), 1, 0, GameFilters::default())
        .await
        .unwrap();
    assert_eq!(translated.items[0].id, source_game.id);
    let beyond = list_games(&db, None, 1, 10, GameFilters::default())
        .await
        .unwrap();
    assert_eq!(beyond.total, 2);
    assert!(beyond.items.is_empty());
    assert_eq!(searched.items[0].name.as_deref(), Some("Zulu"));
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
    db.execute_unprepared(&format!("UPDATE games SET clear = NULL WHERE id = '{}'; UPDATE games SET clear = 3 WHERE id = '{}'; UPDATE games SET clear = 2 WHERE id = '{}'", first.id, second.id, third.id)).await.unwrap();
    let filtered = list_games(
        &db,
        None,
        1,
        0,
        GameFilters {
            statuses: vec![1, 3],
            tags: vec!["剧情".into(), " suspense ".into(), "自定义".into()],
            nsfw: Some(false),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(filtered.total, 1);
    assert_eq!(filtered.items[0].id, first.id);
    assert!(filtered.next_offset.is_none());
    assert!(!json!(filtered).to_string().contains("SECRET"));
    let page = list_games(
        &db,
        None,
        1,
        0,
        GameFilters {
            statuses: vec![1, 3],
            order: Some(SortOrder::Desc),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(page.total, 2);
    assert_eq!(page.items[0].id, second.id);
    assert_eq!(page.next_offset, Some(1));
    for options in [
        GameFilters {
            statuses: vec![6],
            ..Default::default()
        },
        GameFilters {
            tags: vec![" ".into()],
            ..Default::default()
        },
        GameFilters {
            sort: GameSort::Manual,
            ..Default::default()
        },
    ] {
        assert!(list_games(&db, None, 20, 0, options).await.is_err());
    }
}

#[tokio::test]
async fn migrated_library_reads_collections_sessions_and_appends_in_order() {
    use migration::{Migrator, MigratorTrait};
    let db = sea_orm::Database::connect("sqlite::memory:").await.unwrap();
    Migrator::up(&db, Some(23)).await.unwrap();
    db.execute_unprepared("
        INSERT INTO games(id,id_type,created_at) VALUES(51,'custom',10),(8,'custom',20);
        INSERT INTO collections(id,name,parent_id) VALUES(1,'收藏',NULL),(3,'收藏夹',1);
        INSERT INTO game_collection_link(game_id,collection_id,sort_order) VALUES(51,3,0),(8,3,1);
        INSERT INTO game_sessions(game_id,start_time,end_time,duration,date) VALUES(51,100,160,1,'1970-01-01');
        INSERT INTO game_statistics(game_id,total_time,session_count,last_played) VALUES(51,1,1,160);
        INSERT INTO savedata(game_id,file,backup_time,file_size) VALUES(51,'savedata_51_1.7z',180,50);
    ").await.unwrap();
    Migrator::up(&db, None).await.unwrap();
    let groups = service::get_root_collection_data(&db, None, None)
        .await
        .unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].game_count, 2);
    let categories = service::get_category_data(&db, groups[0].id, None, None)
        .await
        .unwrap();
    assert_eq!(categories[0].name, "收藏夹");
    let members = service::get_collection_game_data(&db, categories[0].id)
        .await
        .unwrap();
    let sessions = service::get_game_sessions_data(&db, members[0], 5, 0)
        .await
        .unwrap();
    assert_eq!(sessions[0].duration, 1);
    assert_eq!(
        service::get_all_game_last_played_data(&db).await.unwrap()[0]
            .game_id
            .0,
        members[0]
    );
    assert!(
        !migration::SchemaManager::new(&db)
            .has_table("savedata")
            .await
            .unwrap()
    );
    let added = service::insert_games_data(
        &db,
        vec![
            insert_data("custom", None, vec![]),
            insert_data("custom", None, vec![]),
        ],
    )
    .await
    .unwrap();
    let library = list_games(&db, None, 0, 0, GameFilters::default())
        .await
        .unwrap();
    assert_eq!(
        library.items.iter().map(|g| g.id).collect::<Vec<_>>(),
        [members[0], members[1], added.ids[0], added.ids[1]]
    );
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
    let group_id = service::create_collection_data(&db, "group".into(), None, 0, None)
        .await
        .unwrap()
        .id
        .0;
    let category_id =
        service::create_collection_data(&db, "category".into(), Some(group_id), 0, None)
            .await
            .unwrap()
            .id
            .0;
    let other = service::create_collection_data(&db, "other".into(), Some(group_id), 1, None)
        .await
        .unwrap()
        .id
        .0;
    service::update_category_games_data(&db, vec![second.id, first.id], category_id)
        .await
        .unwrap();
    service::add_collection_game_data(&db, vec![third.id], vec![other])
        .await
        .unwrap();
    let category = list_games(
        &db,
        None,
        0,
        0,
        GameFilters {
            collection_id: Some(category_id),
            sort: GameSort::Manual,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(category.total, 2);
    assert_eq!(category.items[0].id, second.id);
    assert_eq!(category.items[1].id, first.id);
    let group = list_games(
        &db,
        None,
        0,
        0,
        GameFilters {
            group_id: Some(group_id),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(group.total, 3);
    service::add_collection_game_data(&db, vec![first.id], vec![other])
        .await
        .unwrap();
    assert_eq!(
        CollectionsRepository::count_games_in_group(&db, group_id)
            .await
            .unwrap(),
        3
    );
    assert_eq!(
        CollectionsRepository::group_game_ids(&db, group_id)
            .await
            .unwrap()
            .len(),
        3
    );
    for options in [
        GameFilters {
            collection_id: Some(group_id),
            ..Default::default()
        },
        GameFilters {
            group_id: Some(category_id),
            ..Default::default()
        },
        GameFilters {
            collection_id: Some(Uuid::now_v7()),
            ..Default::default()
        },
    ] {
        assert!(list_games(&db, None, 20, 0, options).await.is_err());
    }
    assert_eq!(
        service::get_collection_game_data(&db, category_id)
            .await
            .unwrap(),
        vec![second.id, first.id]
    );
}
