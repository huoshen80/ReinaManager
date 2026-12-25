//! 换库日志先于文件移动落盘，启动时先回退未提交的替换，避免创建空库。
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Serialize, Deserialize)]
enum Record {
    Move { from: PathBuf, to: PathBuf },
    Cancel,
    Undone,
    Committed,
}

pub struct ImportJournal {
    path: PathBuf,
    failed: AtomicBool,
}

impl ImportJournal {
    pub fn begin(target: &Path) -> Result<Self, String> {
        let path = target.with_extension("import-journal");
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .and_then(|file| file.sync_all())
            .map_err(|e| format!("创建换库恢复日志失败: {e}"))?;
        Ok(Self {
            path,
            failed: AtomicBool::new(false),
        })
    }

    fn append(&self, record: &Record) -> std::io::Result<()> {
        self.append_with(record, |file, bytes| {
            file.write_all(bytes)?;
            file.sync_all()
        })
    }

    fn append_with(
        &self,
        record: &Record,
        write: impl FnOnce(&mut fs::File, &[u8]) -> std::io::Result<()>,
    ) -> std::io::Result<()> {
        if self.failed.load(Ordering::Acquire) {
            return Err(std::io::Error::other(
                "换库日志写入曾失败，停止移动并保留现场",
            ));
        }
        let mut bytes = serde_json::to_vec(record)?;
        bytes.push(b'\n');
        let result = fs::OpenOptions::new()
            .append(true)
            .open(&self.path)
            .and_then(|mut file| write(&mut file, &bytes));
        if result.is_err() {
            // 部分写入后不能追加回滚记录，否则会将半条记录拼成不可解析的完整行。
            self.failed.store(true, Ordering::Release);
        }
        result
    }

    pub fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        self.append(&Record::Move {
            from: from.into(),
            to: to.into(),
        })?;
        if let Err(error) = fs::rename(from, to) {
            self.append(&Record::Cancel)?;
            return Err(error);
        }
        Ok(())
    }

    pub fn complete(&self) -> Result<(), String> {
        self.append(&Record::Committed)
            .map_err(|e| format!("提交换库日志失败: {e}"))?;
        if let Err(error) = self.clear() {
            log::warn!("换库已提交，日志将在下次启动清理: {error}");
        }
        Ok(())
    }

    pub fn clear(&self) -> Result<(), String> {
        fs::remove_file(&self.path).map_err(|e| format!("清理换库日志失败: {e}"))
    }
}

pub fn recover_interrupted_import(target: &Path) -> Result<(), String> {
    let journal = ImportJournal {
        path: target.with_extension("import-journal"),
        failed: AtomicBool::new(false),
    };
    let bytes = match fs::read(&journal.path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("读取换库恢复日志失败: {e}")),
    };
    let mut moves = Vec::new();
    let mut committed = false;
    let complete_length = bytes
        .iter()
        .rposition(|byte| *byte == b'\n')
        .map_or(0, |index| index + 1);
    if complete_length != bytes.len() {
        let file = fs::OpenOptions::new()
            .write(true)
            .open(&journal.path)
            .map_err(|e| e.to_string())?;
        file.set_len(complete_length as u64)
            .and_then(|()| file.sync_all())
            .map_err(|e| e.to_string())?;
    }
    // 最后一条未写完的记录没有取得 sync_all 成功，后续移动尚未开始。
    for line in bytes.split_inclusive(|byte| *byte == b'\n') {
        if !line.ends_with(b"\n") {
            break;
        }
        match serde_json::from_slice::<Record>(line)
            .map_err(|e| format!("换库恢复日志损坏，停止启动: {e}"))?
        {
            Record::Move { from, to } => moves.push((from, to)),
            Record::Cancel | Record::Undone => {
                moves.pop().ok_or("换库恢复日志顺序无效")?;
            }
            Record::Committed => committed = true,
        }
    }
    if !committed {
        for (from, to) in moves.iter().rev() {
            let exists = |path: &Path| -> Result<bool, String> {
                match fs::symlink_metadata(path) {
                    Ok(meta) if meta.file_type().is_symlink() => {
                        Err(format!("恢复路径是链接，停止恢复: {}", path.display()))
                    }
                    Ok(_) => Ok(true),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
                    Err(e) => Err(format!("检查恢复路径失败: {e}")),
                }
            };
            match (exists(from)?, exists(to)?) {
                (false, true) => {
                    if let Some(parent) = from.parent() {
                        fs::create_dir_all(parent).map_err(|e| format!("重建恢复目录失败: {e}"))?;
                    }
                    fs::rename(to, from).map_err(|e| format!("回退换库失败，保留日志: {e}"))?;
                }
                (true, false) => {}
                _ => {
                    return Err(format!(
                        "换库恢复路径冲突或丢失，停止启动: {} / {}",
                        from.display(),
                        to.display()
                    ));
                }
            }
            journal
                .append(&Record::Undone)
                .map_err(|e| format!("记录换库恢复进度失败: {e}"))?;
        }
    }
    if !target.is_file() {
        return Err("换库恢复后数据库缺失，禁止创建空库".into());
    }
    journal.clear()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_append_stops_rollback_writes_and_restart_recovers() {
        let root =
            std::env::temp_dir().join(format!("reina-import-recovery-{}", uuid::Uuid::now_v7()));
        fs::create_dir(&root).unwrap();
        let target = root.join("library.db");
        let old = root.join("old.db");
        let staged = root.join("staged.db");
        fs::write(&target, b"original").unwrap();
        fs::write(&staged, b"replacement").unwrap();
        let journal = ImportJournal::begin(&target).unwrap();
        journal.rename(&target, &old).unwrap();
        assert!(
            journal
                .append_with(
                    &Record::Move {
                        from: staged.clone(),
                        to: target.clone()
                    },
                    |file, bytes| {
                        file.write_all(&bytes[..bytes.len() / 2])?;
                        Err(std::io::Error::other("注入日志磁盘写入失败"))
                    }
                )
                .is_err()
        );
        let interrupted = fs::read(&journal.path).unwrap();
        assert!(journal.rename(&old, &target).is_err());
        assert_eq!(fs::read(&journal.path).unwrap(), interrupted);
        assert!(!target.exists());
        recover_interrupted_import(&target).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"original");
        assert_eq!(fs::read(&staged).unwrap(), b"replacement");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn every_interrupted_move_restores_original_database_and_covers() {
        for cut in 0..=4 {
            let root = std::env::temp_dir()
                .join(format!("reina-import-recovery-{}", uuid::Uuid::now_v7()));
            fs::create_dir(&root).unwrap();
            let target = root.join("library.db");
            let staged = root.join("staged.db");
            let rollback = root.join("old.db");
            let custom = root.join("custom");
            let old_custom = root.join("old-custom");
            let incoming = root.join("incoming");
            fs::write(&target, b"original").unwrap();
            fs::write(&staged, b"replacement").unwrap();
            fs::create_dir(&custom).unwrap();
            fs::write(custom.join("cover"), b"original cover").unwrap();
            fs::create_dir(&incoming).unwrap();
            fs::write(incoming.join("cover"), b"replacement cover").unwrap();
            let journal = ImportJournal::begin(&target).unwrap();
            let moves = [
                (&target, &rollback),
                (&staged, &target),
                (&custom, &old_custom),
                (&incoming, &custom),
            ];
            for (from, to) in moves.iter().take(cut) {
                journal.rename(from, to).unwrap();
            }
            if let Some((from, to)) = moves.get(cut) {
                journal
                    .append(&Record::Move {
                        from: (*from).clone(),
                        to: (*to).clone(),
                    })
                    .unwrap();
            }
            recover_interrupted_import(&target).unwrap();
            recover_interrupted_import(&target).unwrap();
            assert_eq!(fs::read(&target).unwrap(), b"original");
            assert_eq!(fs::read(custom.join("cover")).unwrap(), b"original cover");
            assert_eq!(fs::read(&staged).unwrap(), b"replacement");
            fs::remove_dir_all(&root).unwrap();
        }
    }

    #[test]
    fn committed_import_survives_restart_and_conflicts_are_preserved() {
        let root =
            std::env::temp_dir().join(format!("reina-import-recovery-{}", uuid::Uuid::now_v7()));
        fs::create_dir(&root).unwrap();
        let target = root.join("library.db");
        let old = root.join("old.db");
        fs::write(&target, b"original").unwrap();
        let journal = ImportJournal::begin(&target).unwrap();
        journal.rename(&target, &old).unwrap();
        fs::write(&target, b"replacement").unwrap();
        assert!(recover_interrupted_import(&target).is_err());
        assert_eq!(fs::read(&old).unwrap(), b"original");
        journal.append(&Record::Committed).unwrap();
        recover_interrupted_import(&target).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"replacement");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn recovery_retries_after_undo_before_progress_write() {
        let root =
            std::env::temp_dir().join(format!("reina-import-recovery-{}", uuid::Uuid::now_v7()));
        fs::create_dir(&root).unwrap();
        let target = root.join("library.db");
        let staged = root.join("staged.db");
        let old = root.join("old.db");
        fs::write(&target, b"original").unwrap();
        fs::write(&staged, b"replacement").unwrap();
        let journal = ImportJournal::begin(&target).unwrap();
        journal.rename(&target, &old).unwrap();
        journal.rename(&staged, &target).unwrap();
        fs::rename(&target, &staged).unwrap();
        fs::OpenOptions::new()
            .append(true)
            .open(&journal.path)
            .unwrap()
            .write_all(b"{\"Und")
            .unwrap();
        recover_interrupted_import(&target).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"original");
        assert_eq!(fs::read(&staged).unwrap(), b"replacement");
        fs::remove_dir_all(&root).unwrap();
    }
}
