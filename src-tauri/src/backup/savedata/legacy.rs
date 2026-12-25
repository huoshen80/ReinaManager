use super::files::is_backup_name;
use super::fs_safety::{ensure_safe_existing_ancestors, reject_path_redirector};
use crate::utils::fs::files_equal;
use std::{fs, io, path::Path};
use uuid::Uuid;

pub(crate) fn migrate_legacy_archive(
    root: &Path,
    game_id: Uuid,
    old_id: i64,
    name: &str,
    size: i64,
) -> io::Result<()> {
    use io::Error;
    let invalid = || Error::new(io::ErrorKind::InvalidData, "无法确认历史归档归属");
    let (prefix, rest) = if let Some(rest) = name.strip_prefix(&format!("savedata_{old_id}_")) {
        ("v1_", rest)
    } else {
        (
            "",
            name.strip_prefix(&format!("savedata_v2_{old_id}_"))
                .ok_or_else(invalid)?,
        )
    };
    // 正式版两种存档名均使用 UTC，原样保留秒级时间和同秒序号，重启仍指向同一目标。
    let (stamp, suffix) = rest.split_at_checked(15).ok_or_else(invalid)?;
    let filename = format!("{prefix}{stamp}Z{suffix}");
    if !is_backup_name(&filename) {
        return Err(invalid());
    }
    let old_dir = root.join(format!("game_{old_id}"));
    let source = old_dir.join(name);
    let dir = root.join(game_id.to_string());
    let target = dir.join(filename);
    ensure_safe_existing_ancestors(&old_dir).map_err(Error::other)?;
    ensure_safe_existing_ancestors(&dir).map_err(Error::other)?;
    let metadata = match fs::symlink_metadata(&source) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            // 上一次可能已经移走了源文件，只是还没来得及删除清单。
            let done = fs::symlink_metadata(&target)?;
            reject_path_redirector(&done, &target).map_err(Error::other)?;
            if done.is_file() && (size <= 0 || done.len() == size as u64) {
                return Ok(());
            }
            return Err(Error::new(
                io::ErrorKind::InvalidData,
                "已迁移归档大小与记录不符",
            ));
        }
        Err(e) => return Err(e),
    };
    reject_path_redirector(&metadata, &source).map_err(Error::other)?;
    if !metadata.is_file() || (size > 0 && metadata.len() != size as u64) {
        return Err(Error::new(
            io::ErrorKind::InvalidData,
            "历史归档类型或大小与记录不符",
        ));
    }
    fs::create_dir_all(&dir)?;
    // 同卷优先创建硬链接，避免中断时留下半个归档。移动盘等不支持时独占复制。
    match fs::hard_link(&source, &target) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(_) => {
            let mut input = fs::File::open(&source)?;
            let mut output = fs::File::create_new(&target)?;
            if let Err(e) = io::copy(&mut input, &mut output).and_then(|_| output.sync_all()) {
                drop(output);
                if let Err(error) = fs::remove_file(&target) {
                    log::warn!("清理未完成备份失败: {error}");
                }
                return Err(e);
            }
        }
    }
    let existing = fs::symlink_metadata(&target)?;
    reject_path_redirector(&existing, &target).map_err(Error::other)?;
    if !existing.is_file() || !files_equal(&source, &target)? {
        return Err(Error::new(
            io::ErrorKind::AlreadyExists,
            "目标文件冲突，保留双方文件",
        ));
    }
    fs::remove_file(&source)?;
    if let Err(e) = fs::remove_dir(&old_dir)
        && e.kind() != io::ErrorKind::DirectoryNotEmpty
    {
        log::warn!("清理旧存档空目录失败 {}: {e}", old_dir.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_verified_copies_can_replace_the_old_archive() {
        let root = std::env::temp_dir().join(Uuid::now_v7().to_string());
        let game = Uuid::now_v7();
        let old = root.join("game_63");
        let new = root.join(game.to_string());
        fs::create_dir_all(&old).unwrap();
        fs::create_dir_all(&new).unwrap();
        let file = "savedata_v2_63_20251219_054139_001.7z";
        let target = new.join("20251219_054139Z_001.7z");
        fs::write(old.join(file), b"data").unwrap();
        assert!(migrate_legacy_archive(&root, game, 63, file, 42).is_err());
        assert!(!target.exists());
        fs::write(&target, b"diff").unwrap();
        assert!(migrate_legacy_archive(&root, game, 63, file, 4).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"diff");
        assert_eq!(fs::read(old.join(file)).unwrap(), b"data");
        fs::write(&target, b"data").unwrap();
        migrate_legacy_archive(&root, game, 63, file, 4).unwrap();
        assert!(!old.exists());
        assert_eq!(fs::read(&target).unwrap(), b"data");
        migrate_legacy_archive(&root, game, 63, file, 4).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"data");
        fs::remove_dir_all(root).unwrap();
    }
}
