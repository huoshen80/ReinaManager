use sea_orm_migration::prelude::*;
use sea_orm_migration::sea_orm::{ConnectionTrait, DbBackend, Statement};
use uuid::Uuid;

#[derive(DeriveMigrationName)]
pub struct Migration {
    pub local_upgrade: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct SavedataMigration {
    pub save_root_path: Option<String>,
    pub files: Vec<LegacyArchive>,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct LegacyArchive {
    pub game_id: String,
    pub old_id: i64,
    pub file: String,
    pub size: i64,
}

pub async fn savedata_migration_path<C: ConnectionTrait>(
    db: &C,
) -> Result<std::path::PathBuf, DbErr> {
    Ok(crate::backup::connected_database_path(db)
        .await?
        .with_extension("savedata-migration.json"))
}

async fn export_savedata<C: ConnectionTrait>(db: &C) -> Result<(), DbErr> {
    let mut files = Vec::new();
    for row in rows(
        db,
        "SELECT m.uuid, s.game_id, s.file, s.file_size
        FROM savedata s JOIN uuid_map m ON m.entity='games' AND m.legacy_id=s.game_id",
    )
    .await?
    {
        files.push(LegacyArchive {
            game_id: row.try_get("", "uuid")?,
            old_id: row.try_get("", "game_id")?,
            file: row.try_get("", "file")?,
            size: row.try_get("", "file_size")?,
        });
    }
    if files.is_empty() {
        return Ok(());
    }
    let save_root_path = rows(db, "SELECT save_root_path FROM user WHERE id=1")
        .await?
        .first()
        .map(|r| r.try_get("", "save_root_path"))
        .transpose()?
        .flatten();
    let path = savedata_migration_path(db).await?;
    let migration = SavedataMigration {
        save_root_path,
        files,
    };
    // 再次执行本迁移意味着上次事务未提交。发布新清单后才允许删表提交。
    migration
        .publish(&path)
        .map_err(|e| DbErr::Custom(format!("保存存档迁移清单失败 {}: {e}", path.display())))
}

impl SavedataMigration {
    fn publish(&self, path: &std::path::Path) -> std::io::Result<()> {
        let tmp = path.with_extension("tmp");
        match std::fs::remove_file(&tmp) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let file = std::fs::File::create_new(&tmp)?;
        let result = (|| -> std::io::Result<()> {
            let mut writer = std::io::BufWriter::new(file);
            serde_json::to_writer(&mut writer, self)?;
            writer.into_inner()?.sync_all()?;
            std::fs::rename(&tmp, path)
        })();
        if let Err(error) = result {
            let _ = std::fs::remove_file(tmp);
            return Err(error);
        }
        #[cfg(unix)]
        std::fs::File::open(path.parent().unwrap())?.sync_all()?;
        Ok(())
    }
}

const TABLES: &[(&str, &str)] = &[
    ("games", "id"),
    ("collections", "id"),
    ("game_sessions", "session_id"),
];
const RELATED: &[&str] = &[
    "games",
    "collections",
    "game_sessions",
    "tasks",
    "game_sources",
    "game_statistics",
    "game_collection_link",
    "cover_assets",
];

async fn rows<C: ConnectionTrait>(
    db: &C,
    sql: impl Into<String>,
) -> Result<Vec<sea_orm_migration::sea_orm::QueryResult>, DbErr> {
    db.query_all_raw(Statement::from_string(DbBackend::Sqlite, sql))
        .await
}

fn mapped_table(table: &str, column: &str) -> Option<&'static str> {
    match column {
        "game_id" => Some("games"),
        "collection_id" | "parent_id" => Some("collections"),
        "session_id" => Some("game_sessions"),
        "id" => TABLES
            .iter()
            .find(|(name, _)| *name == table)
            .map(|(name, _)| *name),
        _ => None,
    }
}

// 按括号与字符串边界拆分列声明，保留生成列表达式及已有约束。
fn definitions(sql: &str) -> Result<Vec<String>, DbErr> {
    let start = sql
        .find('(')
        .ok_or_else(|| DbErr::Custom("无法识别建表 SQL".into()))?;
    let end = sql
        .rfind(')')
        .ok_or_else(|| DbErr::Custom("无法识别建表 SQL".into()))?;
    let mut depth = 0;
    let mut quote = None;
    let mut offset = start + 1;
    let mut result = Vec::new();
    for (i, c) in sql.char_indices().filter(|(i, _)| *i > start && *i < end) {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '\'' | '"' | '`' => quote = Some(c),
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                result.push(sql[offset..i].trim().to_string());
                offset = i + 1;
            }
            _ => {}
        }
    }
    result.push(sql[offset..end].trim().to_string());
    Ok(result)
}

fn check_uuid(value: &str) -> Result<(), DbErr> {
    let uuid = Uuid::parse_str(value).map_err(|e| DbErr::Custom(e.to_string()))?;
    if uuid.get_version_num() != 7
        || uuid.get_variant() != uuid::Variant::RFC4122
        || uuid.to_string() != value
    {
        return Err(DbErr::Custom("数据库包含非规范 UUIDv7".into()));
    }
    Ok(())
}

pub async fn validate_identity_database<C: ConnectionTrait>(db: &C) -> Result<(), DbErr> {
    if !rows(db, "PRAGMA foreign_key_check").await?.is_empty() {
        return Err(DbErr::Custom("UUID 迁移发现外键损坏".into()));
    }
    let integrity = rows(db, "PRAGMA integrity_check").await?;
    if integrity.len() != 1 || integrity[0].try_get::<String>("", "integrity_check")? != "ok" {
        return Err(DbErr::Custom("UUID 迁移完整性校验失败".into()));
    }
    for table in RELATED {
        let columns = rows(db, format!("PRAGMA table_xinfo({table})")).await?;
        if columns.is_empty() {
            return Err(DbErr::Custom(format!("缺少目标表 {table}")));
        }
        let required: &[&str] = match *table {
            "games" => &["id", "created_at"],
            "collections" => &["id", "parent_id"],
            "game_sessions" => &["session_id", "game_id"],
            "cover_assets" => &["id", "game_id"],
            "tasks" => &["id"],
            "game_collection_link" => &["game_id", "collection_id"],
            _ => &["game_id"],
        };
        let key: &[&str] = match *table {
            "game_collection_link" => &["game_id", "collection_id"],
            "game_sources" => &["game_id", "source"],
            "game_statistics" => &["game_id"],
            "game_sessions" => &["session_id"],
            _ => &["id"],
        };
        for (i, name) in key.iter().enumerate() {
            if !columns.iter().any(|c| {
                c.try_get::<String>("", "name").is_ok_and(|n| n == *name)
                    && c.try_get::<i32>("", "pk")
                        .is_ok_and(|pk| pk == i as i32 + 1)
            }) {
                return Err(DbErr::Custom(format!("{table} 缺少主键列 {name}")));
            }
        }
        for name in required {
            if !columns
                .iter()
                .any(|c| c.try_get::<String>("", "name").is_ok_and(|n| n == *name))
            {
                return Err(DbErr::Custom(format!("缺少目标列 {table}.{name}")));
            }
        }
        if *table == "game_collection_link"
            && columns
                .iter()
                .any(|c| c.try_get::<String>("", "name").is_ok_and(|n| n == "id"))
        {
            return Err(DbErr::Custom("合集成员仍使用旧主键".into()));
        }
        for column in columns {
            let name: String = column.try_get("", "name")?;
            if *table == "tasks" && name == "id" {
                if !column
                    .try_get::<String>("", "type")?
                    .eq_ignore_ascii_case("INTEGER")
                {
                    return Err(DbErr::Custom(format!("{table}.{name} 不是必填整数")));
                }
                continue;
            }
            if mapped_table(table, &name).is_none() && !(*table == "cover_assets" && name == "id") {
                continue;
            }
            if column.try_get::<String>("", "type")?.to_uppercase() != "TEXT" {
                return Err(DbErr::Custom(format!("{table}.{name} 不是 TEXT")));
            }
            if name != "parent_id" && column.try_get::<i32>("", "notnull")? != 1 {
                return Err(DbErr::Custom(format!("{table}.{name} 缺少非空约束")));
            }
            for row in rows(
                db,
                format!(
                    "SELECT DISTINCT \"{name}\" AS value FROM {table} WHERE \"{name}\" IS NOT NULL"
                ),
            )
            .await?
            {
                check_uuid(&row.try_get::<String>("", "value")?)?;
            }
        }
    }
    Ok(())
}

async fn rebuild_tables<C: ConnectionTrait>(txn: &C) -> Result<(), DbErr> {
    // SQLite 改名会同步改写外键。先保存原始定义，让旧表和新表各自引用同一组父表。
    let mut tables = Vec::new();
    let mut indexes = Vec::new();
    for &table in RELATED {
        if table == "tasks" {
            continue;
        }
        let original = rows(
            txn,
            format!("SELECT sql FROM sqlite_master WHERE type='table' AND name='{table}'"),
        )
        .await?;
        let sql: String = original
            .first()
            .ok_or_else(|| DbErr::Custom(format!("缺少表 {table}")))?
            .try_get("", "sql")?;
        tables.push((table, sql));
        indexes.extend(rows(txn, format!("SELECT sql FROM sqlite_master WHERE type='index' AND tbl_name='{table}' AND sql IS NOT NULL AND name <> 'idx_game_collection_link_unique'")).await?);
    }
    for (table, _) in &tables {
        txn.execute_unprepared(&format!("ALTER TABLE {table} RENAME TO uuid_old_{table}"))
            .await?;
    }
    for (table, sql) in &tables {
        rebuild_table(txn, table, sql).await?;
    }
    for (table, _) in tables.iter().rev() {
        txn.execute_unprepared(&format!("DROP TABLE uuid_old_{table}"))
            .await?;
    }
    for index in indexes {
        txn.execute_unprepared(&index.try_get::<String>("", "sql")?)
            .await?;
    }
    Ok(())
}

async fn rebuild_table<C: ConnectionTrait>(txn: &C, table: &str, sql: &str) -> Result<(), DbErr> {
    let columns = rows(txn, format!("PRAGMA table_xinfo(uuid_old_{table})")).await?;
    let mut defs = Vec::new();
    for definition in definitions(sql)? {
        let token = definition.split_whitespace().next().unwrap_or("");
        let name = token.trim_matches(['"', '`', '[', ']']);
        if table == "game_collection_link" && name == "id" {
            continue;
        }
        if mapped_table(table, name).is_some() {
            let rest = definition[token.len()..].trim_start();
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let constraints = rest[end..]
                .replace("AUTOINCREMENT", "")
                .replace("autoincrement", "");
            let nullability =
                if name == "parent_id" || constraints.to_uppercase().contains("NOT NULL") {
                    ""
                } else {
                    " NOT NULL"
                };
            defs.push(format!("{token} TEXT{nullability}{constraints} CHECK ({token} IS NULL OR (length({token})=36 AND {token}=lower({token}) AND substr({token},9,1)='-' AND substr({token},14,1)='-' AND substr({token},19,1)='-' AND substr({token},24,1)='-' AND substr({token},15,1)='7' AND substr({token},20,1) IN ('8','9','a','b') AND length(replace({token},'-',''))=32 AND replace({token},'-','') NOT GLOB '*[^0-9a-f]*'))"));
        } else {
            defs.push(definition);
        }
    }
    if table == "game_collection_link" {
        defs.push("PRIMARY KEY(game_id, collection_id)".into());
    }
    txn.execute_unprepared(&format!("CREATE TABLE {table} ({})", defs.join(",")))
        .await?;
    let mut names = Vec::new();
    let mut values = Vec::new();
    for column in columns {
        let name: String = column.try_get("", "name")?;
        if column.try_get::<i32>("", "hidden")? != 0
            || (table == "game_collection_link" && name == "id")
        {
            continue;
        }
        if name.contains('"') {
            return Err(DbErr::Custom(format!("不支持自定义列 {table}.{name}")));
        }
        names.push(format!("\"{name}\""));
        if let Some(entity) = mapped_table(table, &name) {
            values.push(format!(
                "(SELECT uuid FROM uuid_map WHERE entity='{entity}' AND legacy_id=old.\"{name}\")"
            ));
        } else {
            values.push(format!("old.\"{name}\""));
        }
    }
    txn.execute_unprepared(&format!(
        "INSERT INTO {table} ({}) SELECT {} FROM uuid_old_{table} old",
        names.join(","),
        values.join(",")
    ))
    .await?;
    if !rows(txn,format!("SELECT 1 WHERE (SELECT COUNT(*) FROM uuid_old_{table}) <> (SELECT COUNT(*) FROM {table})")).await?.is_empty() {
        return Err(DbErr::Custom(format!("{table} 迁移行数不一致")));
    }
    Ok(())
}

async fn migrate_tasks<C: ConnectionTrait>(txn: &C) -> Result<(), DbErr> {
    // 未知版本保留原始数据，尤其不能把待执行的旧任务交给新下载器。
    txn.execute_unprepared(
        "
        UPDATE tasks SET status='failed', error_code='unsupported_legacy_task',
            error_message='旧安装任务格式不兼容，请重新创建任务'
        WHERE task_type <> 'game_install' OR json_extract(payload_json,'$.v') IS NOT 1
           OR (result_json IS NOT NULL AND (
                json_extract(result_json,'$.version') IS NOT 1
                OR json_type(result_json,'$.install_path') IS NOT 'text'
                OR coalesce(json_type(result_json,'$.game_id'),'null') NOT IN ('integer','null')
           ))",
    )
    .await?;
    for row in rows(txn, "SELECT id,result_json FROM tasks WHERE error_code IS NOT 'unsupported_legacy_task' AND result_json IS NOT NULL").await? {
        let raw: String = row.try_get("", "result_json")?;
        let mut result: serde_json::Value = serde_json::from_str(&raw).map_err(|e|DbErr::Custom(e.to_string()))?;
        if let Some(old) = result["game_id"].as_i64() {
            let mapped = rows(txn,format!("SELECT uuid FROM uuid_map WHERE entity='games' AND legacy_id={old}")).await?;
            result["game_id"] = if let Some(game) = mapped.first() {
                game.try_get::<String>("","uuid")?.into()
            } else {
                result["legacy_deleted_game_id"] = old.into();
                serde_json::Value::Null
            };
        }
        result["version"] = 2.into();
        txn.execute_raw(Statement::from_sql_and_values(DbBackend::Sqlite,
            "UPDATE tasks SET result_json=? WHERE id=?",
            [result.to_string().into(), row.try_get::<i64>("","id")?.into()])).await?;
    }
    Ok(())
}

async fn check_source<C: ConnectionTrait>(db: &C) -> Result<(), DbErr> {
    if !rows(db, "PRAGMA foreign_key_check").await?.is_empty() {
        return Err(DbErr::Custom(
            "旧数据库存在孤立引用，已停止 UUID 迁移".into(),
        ));
    }
    // 未知对象可能依赖旧身份或成员表 id，拒绝静默丢弃。
    for row in rows(
        db,
        "SELECT type, name, tbl_name, sql FROM sqlite_master WHERE type IN ('trigger', 'view')",
    )
    .await?
    {
        let sql: String = row.try_get("", "sql")?;
        if sql.to_lowercase().contains("savedata")
            || RELATED
                .iter()
                .any(|table| sql.to_lowercase().contains(table))
        {
            return Err(DbErr::Custom(format!(
                "UUID 迁移不支持自定义对象 {}",
                row.try_get::<String>("", "name")?
            )));
        }
    }
    if !rows(db, "SELECT 1 FROM game_collection_link GROUP BY game_id,collection_id HAVING COUNT(*)>1 LIMIT 1").await?.is_empty() {
            return Err(DbErr::Custom("旧数据库存在重复合集成员".into()));
        }
    let cycles = rows(db, "WITH RECURSIVE ancestry(origin,id,parent_id) AS (SELECT id,id,parent_id FROM collections UNION SELECT a.origin,c.id,c.parent_id FROM ancestry a JOIN collections c ON c.id=a.parent_id) SELECT origin FROM ancestry WHERE origin=parent_id LIMIT 1").await?;
    if !cycles.is_empty() {
        return Err(DbErr::Custom("合集父级存在循环".into()));
    }
    Ok(())
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }

    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let txn = manager.get_connection();
        check_source(txn).await?;
        txn.execute_unprepared("CREATE TEMP TABLE uuid_map(entity TEXT NOT NULL, legacy_id INTEGER NOT NULL, uuid TEXT NOT NULL, PRIMARY KEY(entity,legacy_id))").await?;
        for (table, key) in TABLES {
            let ids = rows(
                txn,
                format!("SELECT {key} AS id FROM {table} ORDER BY {key}"),
            )
            .await?;
            // 大库的会话数量远超游戏数量，分批发号并使用复合主键查询映射。
            for chunk in ids.chunks(200) {
                let mut values = Vec::with_capacity(chunk.len());
                for row in chunk {
                    let old: i64 = row.try_get("", "id")?;
                    values.push(format!("('{table}',{old},'{}')", Uuid::now_v7()));
                }
                txn.execute_unprepared(&format!(
                    "INSERT INTO uuid_map VALUES {}",
                    values.join(",")
                ))
                .await?;
            }
        }

        if self.local_upgrade {
            export_savedata(txn).await?;
        }
        txn.execute_unprepared("DROP TABLE savedata").await?;
        rebuild_tables(txn).await?;
        migrate_tasks(txn).await?;
        txn.execute_unprepared("DROP TABLE temp.uuid_map").await?;
        validate_identity_database(txn).await
    }
    async fn down(&self, _: &SchemaManager) -> Result<(), DbErr> {
        Err(DbErr::Custom(
            "UUID 迁移不可降级，请恢复迁移前数据库与资源备份".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sea_orm_migration::sea_orm::Database;

    #[tokio::test]
    async fn preserves_relationships_order_and_reentry() {
        let db = Database::connect("sqlite::memory:").await.unwrap();
        crate::Migrator::up(&db, Some(23)).await.unwrap();
        db.execute_unprepared(r#"
            INSERT INTO games(id,id_type,custom_data) VALUES(12,'custom','{"name":"旧游戏","user_rating":8}'),(44,'custom',NULL);
            INSERT INTO collections(id,name,parent_id,sort_order) VALUES(1,'组',NULL,0),(2,'类',1,5);
            INSERT INTO game_collection_link(game_id,collection_id,sort_order) VALUES(12,2,9);
            INSERT INTO game_sources(game_id,source,external_id,data) VALUES(12,'bgm','42','{"score":7.5}');
            INSERT INTO savedata(id,game_id,file,backup_time,file_size) VALUES(3,12,'savedata_v2_test.7z',123,99);
            INSERT INTO game_sessions(session_id,game_id,start_time,end_time,duration,date) VALUES(4,12,100,160,1,'2026-01-01');
            INSERT INTO game_statistics(game_id,total_time,session_count) VALUES(12,1,1);
        "#).await.unwrap();
        crate::Migrator::up(&db, None).await.unwrap();
        let first = rows(&db, "SELECT id,user_rating FROM games WHERE user_rating=8")
            .await
            .unwrap();
        let id: String = first[0].try_get("", "id").unwrap();
        assert_eq!(first[0].try_get::<f64>("", "user_rating").unwrap(), 8.0);
        let projection = rows(&db, "
            SELECT g.id, s.score, a.total_time, a.session_count, t.start_time, t.duration, c.sort_order,
                   r.name AS root
            FROM games g
            JOIN game_sources s ON s.game_id=g.id
            JOIN game_sessions t ON t.game_id=g.id
            JOIN game_statistics a ON a.game_id=g.id
            JOIN game_collection_link l ON l.game_id=g.id
            JOIN collections c ON c.id=l.collection_id
            JOIN collections r ON c.parent_id=r.id AND r.parent_id IS NULL
        ").await.unwrap();
        assert_eq!(projection.len(), 1);
        let row = &projection[0];
        assert_eq!(row.try_get::<String>("", "id").unwrap(), id);
        assert_eq!(row.try_get::<String>("", "root").unwrap(), "组");
        assert_eq!(row.try_get::<f64>("", "score").unwrap(), 7.5);
        for (field, value) in [
            ("start_time", 100),
            ("duration", 1),
            ("total_time", 1),
            ("session_count", 1),
            ("sort_order", 5),
        ] {
            assert_eq!(row.try_get::<i32>("", field).unwrap(), value);
        }
        let linked = rows(&db,"SELECT g.id,l.sort_order,c.name FROM games g JOIN game_collection_link l ON l.game_id=g.id JOIN collections c ON c.id=l.collection_id").await.unwrap();
        assert_eq!(linked.len(), 1);
        assert_eq!(linked[0].try_get::<String>("", "id").unwrap(), id);
        assert_eq!(linked[0].try_get::<i32>("", "sort_order").unwrap(), 9);
        assert_eq!(linked[0].try_get::<String>("", "name").unwrap(), "类");
        crate::Migrator::up(&db, None).await.unwrap();
        assert_eq!(
            rows(&db, "SELECT id FROM games WHERE user_rating=8")
                .await
                .unwrap()[0]
                .try_get::<String>("", "id")
                .unwrap(),
            id
        );
        assert!(db
            .execute_unprepared("INSERT INTO games(id,id_type) VALUES('invalid','custom')")
            .await
            .is_err());
        db.execute_unprepared(&format!("DELETE FROM games WHERE id='{id}'"))
            .await
            .unwrap();
        assert!(!SchemaManager::new(&db).has_table("savedata").await.unwrap());
    }

    #[tokio::test]
    async fn empty_library_and_failed_rebuild_restore_foreign_keys() {
        let db = Database::connect("sqlite::memory:").await.unwrap();
        crate::Migrator::up(&db, Some(23)).await.unwrap();
        db.execute_unprepared("CREATE INDEX custom_member_id ON game_collection_link(id)")
            .await
            .unwrap();
        let manager = SchemaManager::new(&db);
        assert!(crate::Migrator::up(&db, None).await.is_err());
        assert!(!manager.has_table("identity_migration_runs").await.unwrap());
        assert_eq!(
            rows(&db, "PRAGMA foreign_keys").await.unwrap()[0]
                .try_get::<i32>("", "foreign_keys")
                .unwrap(),
            1
        );
        db.execute_unprepared("DROP INDEX custom_member_id")
            .await
            .unwrap();
        crate::Migrator::up(&db, None).await.unwrap();
        assert!(rows(&db, "SELECT name FROM sqlite_master WHERE name GLOB 'identity_migration_*' UNION ALL SELECT name FROM sqlite_temp_master WHERE name='uuid_map'")
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn converts_task_references_and_isolates_unknown_payloads() {
        let db = Database::connect("sqlite::memory:").await.unwrap();
        crate::Migrator::up(&db, Some(23)).await.unwrap();
        db.execute_unprepared(r#"
            INSERT INTO games(id,id_type) VALUES(7,'custom');
            INSERT INTO tasks(id,task_type,title,status,payload_json,result_json,created_at,updated_at) VALUES
            (1,'game_install','已有','completed','{"v":1}','{"version":1,"game_id":7,"install_path":"D:/games/one"}',1,1),
            (2,'game_install','已删除','completed','{"v":1}','{"version":1,"game_id":999,"install_path":"D:/games/two"}',1,1),
            (3,'game_install','未知','paused','{"v":99}','{"version":1,"game_id":7}',1,1),
            (4,'game_install','损坏','completed','{"v":1}','{"version":1,"game_id":"7"}',1,1);
        "#).await.unwrap();
        crate::Migrator::up(&db, None).await.unwrap();
        let game: String = rows(&db, "SELECT id FROM games").await.unwrap()[0]
            .try_get("", "id")
            .unwrap();
        for row in rows(&db, "SELECT title,status,result_json FROM tasks")
            .await
            .unwrap()
        {
            let title: String = row.try_get("", "title").unwrap();
            let result: serde_json::Value =
                serde_json::from_str(&row.try_get::<String>("", "result_json").unwrap()).unwrap();
            match title.as_str() {
                "已有" => {
                    assert_eq!(result["version"], 2);
                    assert_eq!(result["game_id"], game);
                    assert_eq!(result["install_path"], "D:/games/one");
                }
                "已删除" => {
                    assert!(matches!(result["game_id"], serde_json::Value::Null));
                    assert_eq!(result["legacy_deleted_game_id"], 999);
                }
                _ => {
                    assert_eq!(row.try_get::<String>("", "status").unwrap(), "failed");
                    assert_eq!(result["version"], 1);
                }
            }
        }
    }
}
