use crate::backup::archive::{create_7z_archive, verify_7z_archive};
use crate::backup::common::{
    BackupResult, acquire_database_backup_operation_lock, ensure_database_backup_available,
    next_backup_filename, resolve_backup_dir, temporary_sibling_path,
};
use crate::database::repository::album_repository::AlbumRepository;
use crate::game::album::AlbumImageRecord;
use sea_orm::DatabaseConnection;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use tauri::State;

const ALBUM_KINDS: [&str; 2] = ["originals", "thumbs"];
const TRANSACTION_DIRECTORIES: [&str; 2] = [".trash", ".staging"];
pub const ALBUM_MANIFEST_FILE: &str = "album_manifest.json";
const ALBUM_MANIFEST_VERSION: u32 = 1;

#[derive(Debug, Serialize, Deserialize)]
pub struct AlbumBackupManifest {
    pub version: u32,
    pub images: Vec<AlbumImageRecord>,
}

impl AlbumBackupManifest {
    pub fn new(images: Vec<AlbumImageRecord>) -> Self {
        Self {
            version: ALBUM_MANIFEST_VERSION,
            images,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version != ALBUM_MANIFEST_VERSION {
            return Err(format!("不支持的相册备份版本: {}", self.version));
        }
        let mut ids = std::collections::HashSet::new();
        let mut orders = std::collections::HashSet::new();
        for image in &self.images {
            if uuid::Uuid::parse_str(&image.id).is_err()
                || image.game_id <= 0
                || !matches!(image.extension.as_str(), "png" | "jpg" | "webp" | "bmp")
                || image.width <= 0
                || image.height <= 0
                || image.sort_order < 0
                || image.created_at <= 0
                || !ids.insert(image.id.as_str())
                || !orders.insert((image.game_id, image.sort_order))
            {
                return Err("相册备份中的元数据无效".into());
            }
        }
        Ok(())
    }
}

fn is_transaction_directory(name: &str) -> bool {
    TRANSACTION_DIRECTORIES.contains(&name)
}

#[tauri::command]
pub async fn backup_album(db: State<'_, DatabaseConnection>) -> Result<BackupResult, String> {
    let _guard = acquire_database_backup_operation_lock().await;
    ensure_database_backup_available()?;
    let backup_dir = resolve_backup_dir(db.inner()).await?;
    let timestamp = chrono::Local::now().format("%Y%m%d_%H%M%S").to_string();
    let name = next_backup_filename(&backup_dir, "reina_album_backup_", &timestamp, ".7z")?;
    let albums = reina_path::get_base_data_dir()?.join("albums");
    backup_album_archive_to(db.inner(), &albums, &backup_dir.join(name)).await
}

pub async fn backup_album_archive_to(
    db: &DatabaseConnection,
    albums_source: &Path,
    archive_path: &Path,
) -> Result<BackupResult, String> {
    ensure_target_does_not_exist(archive_path)?;
    let temporary_archive = temporary_sibling_path(archive_path, "reina-album-creating")?;
    let staging = std::env::temp_dir().join(format!("reina-album-backup-{}", uuid::Uuid::now_v7()));
    let result = async {
        fs::create_dir_all(staging.join("albums"))
            .map_err(|error| format!("创建相册备份临时目录失败: {error}"))?;
        match fs::symlink_metadata(albums_source) {
            Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {
                scan_and_copy_albums(albums_source, &staging.join("albums"))?;
            }
            Ok(_) => return Err("相册路径不是普通目录，无法备份".into()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("读取相册目录失败: {error}")),
        }
        let images: Vec<AlbumImageRecord> = AlbumRepository::list_all(db)
            .await
            .map_err(|error| format!("读取相册备份元数据失败: {error}"))?
            .into_iter()
            .map(AlbumImageRecord::from)
            .collect();
        let manifest = AlbumBackupManifest::new(images);
        manifest.validate()?;
        validate_manifest_files(&manifest, &staging.join("albums"))?;
        fs::write(
            staging.join(ALBUM_MANIFEST_FILE),
            serde_json::to_vec_pretty(&manifest)
                .map_err(|error| format!("生成相册备份元数据失败: {error}"))?,
        )
        .map_err(|error| format!("写入相册备份元数据失败: {error}"))?;
        create_7z_archive(&staging, &temporary_archive)
            .map_err(|error| format!("创建相册备份失败: {error}"))?;
        verify_7z_archive(&temporary_archive, false)
            .map_err(|error| format!("校验相册备份失败: {error}"))?;
        ensure_target_does_not_exist(archive_path)?;
        fs::rename(&temporary_archive, archive_path)
            .map_err(|error| format!("发布相册备份失败: {error}"))?;
        log::info!("相册备份成功: {}", archive_path.display());
        Ok(BackupResult {
            success: true,
            path: Some(archive_path.to_string_lossy().into_owned()),
            message: "相册备份成功".into(),
        })
    }
    .await;
    if let Err(error) = fs::remove_dir_all(&staging) {
        log::warn!("清理相册备份临时目录失败 {}: {error}", staging.display());
    }
    if result.is_err() {
        let _ = fs::remove_file(&temporary_archive);
    }
    result
}

pub fn validate_manifest_files(
    manifest: &AlbumBackupManifest,
    albums_root: &Path,
) -> Result<(), String> {
    for image in &manifest.images {
        let original = albums_root
            .join(image.game_id.to_string())
            .join("originals")
            .join(format!("{}.{}", image.id, image.extension));
        let thumbnail = albums_root
            .join(image.game_id.to_string())
            .join("thumbs")
            .join(format!("{}.webp", image.id));
        if !original.is_file() || !thumbnail.is_file() {
            return Err(format!("相册备份缺少图片文件: {}", image.original_name));
        }
    }
    Ok(())
}

fn ensure_target_does_not_exist(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(_) => Err(format!("相册备份目标已存在，拒绝覆盖: {}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("检查相册备份目标失败: {error}")),
    }
}

/// 相册备份只收录正式资产，跳过删除事务使用的 `.trash` 中间目录。
pub fn scan_and_copy_albums(source: &Path, destination: &Path) -> Result<(), String> {
    fs::create_dir_all(destination).map_err(|error| format!("创建相册备份目录失败: {error}"))?;
    for game_entry in
        fs::read_dir(source).map_err(|error| format!("读取相册备份来源失败: {error}"))?
    {
        let game_entry = game_entry.map_err(|error| format!("读取相册目录项失败: {error}"))?;
        let file_name = game_entry.file_name();
        let name = file_name.to_string_lossy();
        if is_transaction_directory(&name) {
            continue;
        }
        let game_id = parse_game_id(&name)?;
        let metadata = fs::symlink_metadata(game_entry.path())
            .map_err(|error| format!("读取相册游戏目录失败: {error}"))?;
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            return Err(format!("相册目录中存在非普通目录: {name}"));
        }
        let target_game = destination.join(game_id.to_string());
        fs::create_dir_all(&target_game)
            .map_err(|error| format!("创建相册备份游戏目录失败: {error}"))?;
        for kind_entry in fs::read_dir(game_entry.path())
            .map_err(|error| format!("读取游戏相册目录失败: {error}"))?
        {
            let kind_entry =
                kind_entry.map_err(|error| format!("读取游戏相册目录项失败: {error}"))?;
            let kind = kind_entry.file_name().to_string_lossy().into_owned();
            if is_transaction_directory(&kind) {
                continue;
            }
            if !ALBUM_KINDS.contains(&kind.as_str()) {
                return Err(format!("相册目录包含不支持的子目录: {kind}"));
            }
            let metadata = fs::symlink_metadata(kind_entry.path())
                .map_err(|error| format!("读取相册资产目录失败: {error}"))?;
            if !metadata.is_dir() || metadata.file_type().is_symlink() {
                return Err(format!("相册资产路径不是普通目录: {kind}"));
            }
            let target_kind = target_game.join(&kind);
            fs::create_dir_all(&target_kind)
                .map_err(|error| format!("创建相册资产备份目录失败: {error}"))?;
            for asset in fs::read_dir(kind_entry.path())
                .map_err(|error| format!("读取相册资产目录失败: {error}"))?
            {
                let asset = asset.map_err(|error| format!("读取相册资产失败: {error}"))?;
                let asset_name = asset.file_name().to_string_lossy().into_owned();
                if !valid_asset_name(&kind, &asset_name) {
                    return Err(format!("相册资产文件名无效: {asset_name}"));
                }
                let metadata = fs::symlink_metadata(asset.path())
                    .map_err(|error| format!("读取相册文件失败: {error}"))?;
                if !metadata.file_type().is_file() {
                    return Err(format!("相册资产不是普通文件: {asset_name}"));
                }
                fs::copy(asset.path(), target_kind.join(&asset_name))
                    .map_err(|error| format!("复制相册文件失败 {asset_name}: {error}"))?;
            }
        }
    }
    Ok(())
}

pub fn valid_archive_directory(parts: &[String]) -> bool {
    if parts.is_empty() || parts[0] != "albums" {
        return false;
    }
    match parts.len() {
        1 => true,
        2 => parse_game_id(&parts[1]).is_ok(),
        3 => parse_game_id(&parts[1]).is_ok() && ALBUM_KINDS.contains(&parts[2].as_str()),
        _ => false,
    }
}

pub fn valid_archive_file(parts: &[String]) -> bool {
    parts.len() == 4
        && parts[0] == "albums"
        && parse_game_id(&parts[1]).is_ok()
        && ALBUM_KINDS.contains(&parts[2].as_str())
        && valid_asset_name(&parts[2], &parts[3])
}

fn parse_game_id(value: &str) -> Result<i32, String> {
    let game_id = value
        .parse::<i32>()
        .map_err(|_| format!("无效的相册游戏目录: {value}"))?;
    if game_id <= 0 || game_id.to_string() != value {
        return Err(format!("无效的相册游戏目录: {value}"));
    }
    Ok(game_id)
}

fn valid_asset_name(kind: &str, name: &str) -> bool {
    let Some((stem, extension)) = name.rsplit_once('.') else {
        return false;
    };
    uuid::Uuid::parse_str(stem).is_ok()
        && match kind {
            "originals" => matches!(extension, "png" | "jpg" | "webp" | "bmp"),
            "thumbs" => extension == "webp",
            _ => false,
        }
}

#[cfg(test)]
mod tests {
    use super::*;
    use migration::{Migrator, MigratorTrait};
    use sea_orm::{ConnectionTrait, Database};

    fn id() -> String {
        uuid::Uuid::now_v7().to_string()
    }

    #[test]
    fn archive_paths_only_accept_uuid_assets_and_known_directories() {
        let id = id();
        assert!(valid_archive_file(&[
            "albums".into(),
            "12".into(),
            "originals".into(),
            format!("{id}.png"),
        ]));
        assert!(valid_archive_file(&[
            "albums".into(),
            "12".into(),
            "thumbs".into(),
            format!("{id}.webp"),
        ]));
        assert!(!valid_archive_file(&[
            "albums".into(),
            "12".into(),
            "originals".into(),
            "../outside.png".into(),
        ]));
        assert!(!valid_archive_directory(&[
            "albums".into(),
            "12".into(),
            ".trash".into(),
        ]));
    }

    #[test]
    fn backup_copy_skips_transaction_trash_and_preserves_assets() {
        let root =
            std::env::temp_dir().join(format!("reina-album-backup-{}", uuid::Uuid::now_v7()));
        let source = root.join("source");
        let id = id();
        fs::create_dir_all(source.join("7/originals")).unwrap();
        fs::create_dir_all(source.join("7/thumbs")).unwrap();
        fs::create_dir_all(source.join(".trash/game-7")).unwrap();
        fs::create_dir_all(source.join("7/.trash/delete-operation")).unwrap();
        fs::write(source.join(format!("7/originals/{id}.png")), b"original").unwrap();
        fs::write(source.join(format!("7/thumbs/{id}.webp")), b"thumb").unwrap();
        fs::write(source.join(".trash/game-7/orphan"), b"trash").unwrap();
        fs::write(source.join("7/.trash/delete-operation/orphan"), b"trash").unwrap();
        let destination = root.join("destination");
        scan_and_copy_albums(&source, &destination).unwrap();
        assert!(destination.join(format!("7/originals/{id}.png")).is_file());
        assert!(destination.join(format!("7/thumbs/{id}.webp")).is_file());
        assert!(!destination.join(".trash").exists());
        assert!(!destination.join("7/.trash").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn album_backup_contains_manifest_and_assets_but_no_database() {
        let root =
            std::env::temp_dir().join(format!("reina-album-manifest-{}", uuid::Uuid::now_v7()));
        let db = Database::connect("sqlite::memory:").await.unwrap();
        db.execute_unprepared("PRAGMA foreign_keys = ON")
            .await
            .unwrap();
        Migrator::up(&db, None).await.unwrap();
        db.execute_unprepared(
            "INSERT INTO games(id, id_type, launch_type) VALUES(1, 'custom', 'local')",
        )
        .await
        .unwrap();
        let id = id();
        let albums = root.join("albums");
        fs::create_dir_all(albums.join("1/originals")).unwrap();
        fs::create_dir_all(albums.join("1/thumbs")).unwrap();
        fs::write(albums.join(format!("1/originals/{id}.png")), b"original").unwrap();
        fs::write(albums.join(format!("1/thumbs/{id}.webp")), b"thumb").unwrap();
        db.execute_unprepared(&format!(
            "INSERT INTO album_images(id, game_id, extension, original_name, width, height, sort_order, created_at) \
             VALUES('{id}', 1, 'png', 'scene.png', 1920, 1080, 0, 1765830000)"
        ))
        .await
        .unwrap();
        let archive = root.join("album.7z");
        backup_album_archive_to(&db, &albums, &archive)
            .await
            .unwrap();
        let output = root.join("output");
        fs::create_dir(&output).unwrap();
        let mut reader =
            sevenz_rust2::ArchiveReader::open(&archive, sevenz_rust2::Password::empty()).unwrap();
        crate::backup::savedata::restore::common::extract_archive(&mut reader, &output).unwrap();
        let manifest: AlbumBackupManifest =
            serde_json::from_slice(&fs::read(output.join(ALBUM_MANIFEST_FILE)).unwrap()).unwrap();
        assert_eq!(manifest.version, 1);
        assert_eq!(manifest.images.len(), 1);
        assert_eq!(manifest.images[0].original_name, "scene.png");
        assert!(
            output
                .join(format!("albums/1/originals/{id}.png"))
                .is_file()
        );
        assert!(!output.join("data").exists());
        db.close().await.unwrap();
        fs::remove_dir_all(root).unwrap();
    }
}
