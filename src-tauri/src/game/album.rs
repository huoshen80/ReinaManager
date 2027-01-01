pub mod assets;

use crate::backup::common::acquire_database_backup_operation_lock;
use crate::database::repository::album_repository::{AlbumInsert, AlbumRepository};
use crate::entity::album_image;
use chrono::Utc;
use sea_orm::{DatabaseConnection, TransactionTrait};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tauri::State;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlbumImageRecord {
    pub id: String,
    pub game_id: i32,
    pub extension: String,
    pub original_name: String,
    pub width: i32,
    pub height: i32,
    pub sort_order: i32,
    pub created_at: i32,
}

impl From<album_image::Model> for AlbumImageRecord {
    fn from(value: album_image::Model) -> Self {
        Self {
            id: value.id,
            game_id: value.game_id,
            extension: value.extension,
            original_name: value.original_name,
            width: value.width,
            height: value.height,
            sort_order: value.sort_order,
            created_at: value.created_at,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AlbumImportFailure {
    pub source_path: String,
    pub file_name: String,
    pub message: String,
}

#[derive(Debug, Serialize)]
pub struct AlbumImportResult {
    pub images: Vec<AlbumImageRecord>,
    pub failures: Vec<AlbumImportFailure>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AlbumDeleteStatus {
    Deleted,
    MissingFile,
    FileInaccessible,
    DeletedWithWarning,
}

#[derive(Debug, Serialize)]
pub struct AlbumDeleteResult {
    pub status: AlbumDeleteStatus,
    pub message: Option<String>,
}

#[tauri::command]
pub async fn list_album_images(
    db: State<'_, DatabaseConnection>,
    game_id: i32,
) -> Result<Vec<AlbumImageRecord>, String> {
    let images = AlbumRepository::list(db.inner(), game_id)
        .await
        .map_err(|error| format!("读取游戏相册失败: {error}"))?;
    Ok(images.into_iter().map(AlbumImageRecord::from).collect())
}

#[tauri::command]
pub async fn import_album_images(
    db: State<'_, DatabaseConnection>,
    game_id: i32,
    source_paths: Vec<String>,
) -> Result<AlbumImportResult, String> {
    let root = reina_path::get_base_data_dir()?;
    import_album_images_at(db.inner(), &root, game_id, source_paths).await
}

#[tauri::command]
pub async fn delete_album_image(
    db: State<'_, DatabaseConnection>,
    image_id: String,
) -> Result<AlbumDeleteResult, String> {
    let root = reina_path::get_base_data_dir()?;
    delete_album_image_at(db.inner(), &root, &image_id).await
}

pub async fn import_album_images_at(
    db: &DatabaseConnection,
    root: &Path,
    game_id: i32,
    source_paths: Vec<String>,
) -> Result<AlbumImportResult, String> {
    if game_id <= 0 {
        return Err("无效的游戏 ID".into());
    }
    if source_paths.len() > assets::MAX_ALBUM_IMPORT_FILES {
        return Err(format!(
            "单次最多导入 {} 张图片",
            assets::MAX_ALBUM_IMPORT_FILES
        ));
    }
    if !AlbumRepository::game_exists(db, game_id)
        .await
        .map_err(|error| format!("检查游戏失败: {error}"))?
    {
        return Err("游戏不存在或已被删除".into());
    }

    let mut prepared = Vec::new();
    let mut failures = Vec::new();
    for source in source_paths {
        let path = PathBuf::from(&source);
        let file_name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| source.clone());
        match assets::prepare(root, game_id, path).await {
            Ok(image) => prepared.push(image),
            Err(message) => failures.push(AlbumImportFailure {
                source_path: source,
                file_name,
                message,
            }),
        }
    }
    if prepared.is_empty() {
        return Ok(AlbumImportResult {
            images: Vec::new(),
            failures,
        });
    }

    let created_at = i32::try_from(Utc::now().timestamp())
        .map_err(|_| "当前时间超出相册支持范围".to_string())?;
    let _guard = acquire_database_backup_operation_lock().await;
    if !AlbumRepository::game_exists(db, game_id)
        .await
        .map_err(|error| format!("检查游戏失败: {error}"))?
    {
        discard_parts(&prepared).await;
        return Err("游戏已被删除，取消导入相册图片".into());
    }

    let transaction = match db.begin().await {
        Ok(transaction) => transaction,
        Err(error) => {
            discard_parts(&prepared).await;
            return Err(format!("开始相册导入事务失败: {error}"));
        }
    };
    let mut order = match AlbumRepository::next_sort_order(&transaction, game_id).await {
        Ok(order) => order,
        Err(error) => {
            discard_parts(&prepared).await;
            return Err(format!("读取相册排序失败: {error}"));
        }
    };
    let mut models = Vec::new();
    let mut records = Vec::new();
    for image in &prepared {
        if let Err(message) = image.promote().await {
            failures.push(AlbumImportFailure {
                source_path: image.source_path.clone(),
                file_name: image.original_name.clone(),
                message,
            });
            image.discard_parts().await;
            continue;
        }
        models.push(AlbumRepository::active_model(
            image.id.clone(),
            AlbumInsert {
                game_id,
                extension: image.extension.clone(),
                original_name: image.original_name.clone(),
                width: image.width,
                height: image.height,
                sort_order: order,
                created_at,
            },
        ));
        records.push(AlbumImageRecord {
            id: image.id.clone(),
            game_id,
            extension: image.extension.clone(),
            original_name: image.original_name.clone(),
            width: image.width,
            height: image.height,
            sort_order: order,
            created_at,
        });
        order = match order.checked_add(1) {
            Some(next) => next,
            None => {
                for image in &prepared {
                    image.remove_targets().await;
                    image.discard_parts().await;
                }
                return Err("相册排序超出支持范围".into());
            }
        };
    }

    let result = async {
        if !models.is_empty() {
            AlbumRepository::insert_in_transaction(&transaction, models)
                .await
                .map_err(|error| format!("保存相册记录失败: {error}"))?;
        }
        transaction
            .commit()
            .await
            .map_err(|error| format!("提交相册导入事务失败: {error}"))
    }
    .await;
    if let Err(error) = result {
        for image in &prepared {
            image.remove_targets().await;
        }
        discard_parts(&prepared).await;
        return Err(error);
    }
    Ok(AlbumImportResult {
        images: records,
        failures,
    })
}

async fn discard_parts(images: &[assets::PreparedAlbumImage]) {
    for image in images {
        image.discard_parts().await;
    }
}

pub async fn delete_album_image_at(
    db: &DatabaseConnection,
    root: &Path,
    image_id: &str,
) -> Result<AlbumDeleteResult, String> {
    let _guard = acquire_database_backup_operation_lock().await;
    let record = AlbumRepository::find(db, image_id)
        .await
        .map_err(|error| format!("读取相册记录失败: {error}"))?
        .ok_or_else(|| "相册图片不存在".to_string())?;
    let original = assets::original_path(root, record.game_id, &record.id, &record.extension)?;
    let thumbnail = assets::thumbnail_path(root, record.game_id, &record.id)?;
    let trash_dir = assets::album_root(root, record.game_id)?
        .join(".trash")
        .join(uuid::Uuid::now_v7().to_string());
    let original_trash = trash_dir.join(format!("original.{}", record.extension));
    let thumbnail_trash = trash_dir.join("thumbnail.webp");

    let original_moved = match move_to_trash(&original, &original_trash).await {
        Ok(moved) => moved,
        Err(error) => {
            return Ok(AlbumDeleteResult {
                status: AlbumDeleteStatus::FileInaccessible,
                message: Some(error),
            });
        }
    };
    let thumbnail_moved = match move_to_trash(&thumbnail, &thumbnail_trash).await {
        Ok(moved) => moved,
        Err(error) => {
            restore_trash(&original_trash, &original).await;
            return Ok(AlbumDeleteResult {
                status: AlbumDeleteStatus::FileInaccessible,
                message: Some(error),
            });
        }
    };

    let transaction = match db.begin().await {
        Ok(transaction) => transaction,
        Err(error) => {
            if original_moved {
                restore_trash(&original_trash, &original).await;
            }
            if thumbnail_moved {
                restore_trash(&thumbnail_trash, &thumbnail).await;
            }
            return Err(format!("开始相册删除事务失败: {error}"));
        }
    };
    let delete_result = async {
        let affected = AlbumRepository::delete_in_transaction(&transaction, &record.id)
            .await
            .map_err(|error| format!("删除相册记录失败: {error}"))?;
        if affected == 0 {
            return Err("相册记录已不存在".to_string());
        }
        transaction
            .commit()
            .await
            .map_err(|error| format!("提交相册删除事务失败: {error}"))
    }
    .await;
    if let Err(error) = delete_result {
        if original_moved {
            restore_trash(&original_trash, &original).await;
        }
        if thumbnail_moved {
            restore_trash(&thumbnail_trash, &thumbnail).await;
        }
        return Err(error);
    }

    let mut cleanup_failed = false;
    if original_moved && !assets::remove_file_if_exists(&original_trash).await {
        cleanup_failed = true;
    }
    if thumbnail_moved && !assets::remove_file_if_exists(&thumbnail_trash).await {
        cleanup_failed = true;
    }
    if cleanup_failed {
        return Ok(AlbumDeleteResult {
            status: AlbumDeleteStatus::DeletedWithWarning,
            message: Some(format!(
                "记录已删除，但临时回收文件未能清理: {}",
                trash_dir.display()
            )),
        });
    }
    let _ = tokio::fs::remove_dir(&trash_dir).await;
    if let Some(trash_root) = trash_dir.parent() {
        // 单次删除完成后不保留空回收目录，正常相册目录只包含正式资产。
        let _ = tokio::fs::remove_dir(trash_root).await;
    }
    Ok(AlbumDeleteResult {
        status: if original_moved {
            AlbumDeleteStatus::Deleted
        } else {
            AlbumDeleteStatus::MissingFile
        },
        message: None,
    })
}

async fn move_to_trash(source: &Path, target: &Path) -> Result<bool, String> {
    let metadata = match tokio::fs::symlink_metadata(source).await {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(format!("无法访问相册文件 {}: {error}", source.display())),
    };
    if !metadata.file_type().is_file() {
        return Err(format!("相册路径不是普通文件: {}", source.display()));
    }
    if let Some(parent) = target.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|error| format!("创建相册回收目录失败: {error}"))?;
    }
    tokio::fs::rename(source, target)
        .await
        .map_err(|error| format!("无法移走相册文件 {}: {error}", source.display()))?;
    Ok(true)
}

async fn restore_trash(source: &Path, target: &Path) {
    if let Err(error) = tokio::fs::rename(source, target).await {
        log::error!(
            "恢复相册文件失败 {} -> {}: {error}",
            source.display(),
            target.display()
        );
    }
}

pub struct StagedAlbumDirectory {
    original: PathBuf,
    staged: PathBuf,
}

impl StagedAlbumDirectory {
    pub async fn restore(&self) {
        restore_trash(&self.staged, &self.original).await;
    }

    pub async fn finish(&self) -> Result<(), String> {
        match tokio::fs::remove_dir_all(&self.staged).await {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }
}

pub async fn stage_game_album_directory(
    game_id: i32,
) -> Result<Option<StagedAlbumDirectory>, String> {
    let root = reina_path::get_base_data_dir()?;
    stage_game_album_directory_at(&root, game_id).await
}

pub async fn stage_game_album_directory_at(
    root: &Path,
    game_id: i32,
) -> Result<Option<StagedAlbumDirectory>, String> {
    let albums_root = root.join("albums");
    let original = albums_root.join(game_id.to_string());
    let metadata = match tokio::fs::symlink_metadata(&original).await {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("无法访问游戏相册目录: {error}")),
    };
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err("游戏相册路径不是普通目录".into());
    }
    let staged = albums_root
        .join(".trash")
        .join(format!("game-{game_id}-{}", uuid::Uuid::now_v7()));
    if let Some(parent) = staged.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|error| format!("创建游戏相册回收目录失败: {error}"))?;
    }
    tokio::fs::rename(&original, &staged)
        .await
        .map_err(|error| format!("暂存待删除的游戏相册目录失败: {error}"))?;
    Ok(Some(StagedAlbumDirectory { original, staged }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgb};
    use migration::{Migrator, MigratorTrait};
    use sea_orm::{ConnectionTrait, Database};

    async fn database() -> DatabaseConnection {
        let db = Database::connect("sqlite::memory:").await.unwrap();
        db.execute_unprepared("PRAGMA foreign_keys = ON")
            .await
            .unwrap();
        Migrator::up(&db, None).await.unwrap();
        db.execute_unprepared(
            "INSERT INTO games(id, id_type, launch_type) VALUES(9, 'custom', 'local')",
        )
        .await
        .unwrap();
        db
    }

    fn temporary_root() -> PathBuf {
        std::env::temp_dir().join(format!("reina-album-flow-{}", uuid::Uuid::now_v7()))
    }

    fn png(path: &Path) {
        let pixels = ImageBuffer::from_pixel(960, 540, Rgb([40_u8, 110, 170]));
        pixels.save(path).unwrap();
    }

    #[tokio::test]
    async fn import_is_ordered_and_delete_removes_files_and_record() {
        let db = database().await;
        let root = temporary_root();
        let source_dir = root.join("source");
        std::fs::create_dir_all(&source_dir).unwrap();
        let first = source_dir.join("第一张.png");
        let second = source_dir.join("第二张.png");
        png(&first);
        png(&second);

        let imported = import_album_images_at(
            &db,
            &root,
            9,
            vec![
                first.to_string_lossy().into_owned(),
                second.to_string_lossy().into_owned(),
            ],
        )
        .await
        .unwrap();
        assert_eq!(imported.images.len(), 2);
        assert_eq!(imported.images[0].sort_order, 0);
        assert_eq!(imported.images[1].sort_order, 1);
        let first_original = assets::original_path(
            &root,
            9,
            &imported.images[0].id,
            &imported.images[0].extension,
        )
        .unwrap();
        assert!(first_original.is_file());

        let deleted = delete_album_image_at(&db, &root, &imported.images[0].id)
            .await
            .unwrap();
        assert_eq!(deleted.status, AlbumDeleteStatus::Deleted);
        assert!(!first_original.exists());
        assert!(
            !assets::album_root(&root, 9)
                .unwrap()
                .join(".trash")
                .exists()
        );
        let remaining = AlbumRepository::list(&db, 9).await.unwrap();
        assert_eq!(remaining.len(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn partial_import_reports_bad_file_without_blocking_valid_image() {
        let db = database().await;
        let root = temporary_root();
        std::fs::create_dir_all(&root).unwrap();
        let valid = root.join("valid.png");
        let invalid = root.join("broken.jpg");
        png(&valid);
        std::fs::write(&invalid, b"broken").unwrap();
        let result = import_album_images_at(
            &db,
            &root,
            9,
            vec![
                valid.to_string_lossy().into_owned(),
                invalid.to_string_lossy().into_owned(),
            ],
        )
        .await
        .unwrap();
        assert_eq!(result.images.len(), 1);
        assert_eq!(result.failures.len(), 1);
        assert_eq!(result.failures[0].file_name, "broken.jpg");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn staged_game_cleanup_is_reversible_until_finished() {
        let root = temporary_root();
        let album_dir = root.join("albums/9");
        std::fs::create_dir_all(&album_dir).unwrap();
        std::fs::write(album_dir.join("marker"), b"data").unwrap();
        let staged = stage_game_album_directory_at(&root, 9)
            .await
            .unwrap()
            .unwrap();
        assert!(!album_dir.exists());
        staged.restore().await;
        assert!(album_dir.join("marker").is_file());
        let staged = stage_game_album_directory_at(&root, 9)
            .await
            .unwrap()
            .unwrap();
        staged.finish().await.unwrap();
        assert!(!album_dir.exists());
        std::fs::remove_dir_all(root).unwrap();
    }
}
