use sea_orm::{ConnectOptions, ConnectionTrait, Database, DbBackend, Statement};
use std::collections::HashSet;
use std::fs;
use std::path::Path;

pub(super) fn legacy_game_id(directory: &str) -> Option<u32> {
    directory.strip_prefix("game_")?.parse().ok()
}

pub(super) fn is_legacy_custom_cover(directory: &str, filename: &str) -> bool {
    let Some(id) = legacy_game_id(directory) else {
        return false;
    };
    let prefix = format!("cover_{id}_");
    let Some(reference) = filename.strip_prefix(&prefix) else {
        return false;
    };
    reference
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-'))
        && matches!(
            reference
                .split(['_', '.'])
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_str(),
            "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp" | "avif" | "ico"
        )
        && !filename.ends_with(".part")
}

/// 迁移前快照保留旧目录；升级后只备份快照中实际关联的 UUID 资产。
pub(super) async fn snapshot_covers(path: &Path) -> Result<Option<HashSet<String>>, String> {
    let url = url::Url::from_file_path(path).map_err(|_| "数据库快照路径无效")?;
    let mut options = ConnectOptions::new(format!("sqlite:{}?mode=ro", url.path()));
    options
        .max_connections(1)
        .min_connections(1)
        .sqlx_logging(false);
    let db = Database::connect(options)
        .await
        .map_err(|e| e.to_string())?;
    let result = async {
        let sql = |query: &str| Statement::from_string(DbBackend::Sqlite, query);
        let Some(_) = db
            .query_one_raw(sql(
                "SELECT 1 FROM pragma_table_info('games') WHERE name='id' AND upper(type)='TEXT'",
            ))
            .await?
        else {
            return Ok(None);
        };
        let files = db
            .query_all_raw(sql(
                "SELECT id || '.' || extension AS filename FROM cover_assets WHERE kind='custom'",
            ))
            .await?
            .into_iter()
            .map(|row| row.try_get("", "filename"))
            .collect::<Result<HashSet<String>, sea_orm::DbErr>>()?;
        Ok::<_, sea_orm::DbErr>(Some(files))
    }
    .await;
    db.close().await.map_err(|e| e.to_string())?;
    result.map_err(|e| e.to_string())
}

pub(super) fn scan_and_copy_custom_covers(
    covers_dir: &Path,
    temp_dir: &Path,
    mut expected: Option<&mut HashSet<String>>,
) -> Result<(), String> {
    for directory in fs::read_dir(covers_dir).map_err(|e| e.to_string())? {
        let directory = directory.map_err(|e| e.to_string())?;
        let name = directory.file_name().to_string_lossy().into_owned();
        if name != "custom" && (expected.is_some() || legacy_game_id(&name).is_none()) {
            continue;
        }
        let kind = directory.file_type().map_err(|e| e.to_string())?;
        if !kind.is_dir() || kind.is_symlink() {
            return Err(format!(
                "自定义封面路径不是普通目录: {}",
                directory.path().display()
            ));
        }
        for file in fs::read_dir(directory.path()).map_err(|e| e.to_string())? {
            let file = file.map_err(|e| e.to_string())?;
            let filename = file.file_name().to_string_lossy().into_owned();
            let selected = if let Some(files) = expected.as_deref_mut() {
                files.remove(&filename)
            } else if name == "custom" {
                file.path().extension().is_some_and(|e| e != "part")
            } else {
                is_legacy_custom_cover(&name, &filename)
            };
            if !selected {
                continue;
            }
            let kind = file.file_type().map_err(|e| e.to_string())?;
            if !kind.is_file() || kind.is_symlink() {
                return Err(format!("自定义封面不是普通文件: {}", file.path().display()));
            }
            let destination = temp_dir.join(&name).join(&filename);
            fs::create_dir_all(destination.parent().unwrap()).map_err(|e| e.to_string())?;
            // 多个旧目录存在同名文件时不能静默覆盖，避免发布不确定的恢复包。
            if destination.try_exists().map_err(|e| e.to_string())? {
                return Err(format!("自定义封面备份路径冲突: {}", destination.display()));
            }
            fs::copy(file.path(), destination).map_err(|e| format!("复制自定义封面失败: {e}"))?;
        }
    }

    Ok(())
}
