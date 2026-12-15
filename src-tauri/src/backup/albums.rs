use std::fs;
use std::path::Path;

const ALBUM_KINDS: [&str; 2] = ["originals", "thumbs"];
const TRANSACTION_DIRECTORIES: [&str; 2] = [".trash", ".staging"];

fn is_transaction_directory(name: &str) -> bool {
    TRANSACTION_DIRECTORIES.contains(&name)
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
}
