use super::files::is_backup_name;
use super::fs_safety::{ensure_safe_existing_ancestors, reject_path_redirector};
use crate::database::repository::settings_repository::{DbSettingsExt, SettingsRepository};
use crate::utils::fs::files_equal;
use sea_orm::DatabaseConnection;
use serde::Serialize;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;
use std::{fs, io};
use tauri::{State, command};
use tokio::sync::{Mutex, MutexGuard};
#[cfg(test)]
use uuid::Uuid;

static SAVEDATA_BACKUP_OPERATION_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SavedataBackupMigrationStatus {
    Completed,
    SavedWithWarning,
}

#[derive(Debug, Serialize)]
pub struct SavedataBackupMigrationFailure {
    pub source_path: Option<String>,
    pub target_path: Option<String>,
    pub message: String,
}

#[derive(Debug, Serialize)]
pub struct SavedataBackupRootMigrationResult {
    pub status: SavedataBackupMigrationStatus,
    pub old_path: Option<String>,
    pub new_path: Option<String>,
    pub message: String,
    pub failures: Vec<SavedataBackupMigrationFailure>,
    pub residue_path: Option<String>,
}

pub(crate) async fn acquire_savedata_backup_operation_lock() -> MutexGuard<'static, ()> {
    SAVEDATA_BACKUP_OPERATION_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .await
}

enum MigrationPlan {
    Ready(PreparedMigration),
    Skip(String),
}

enum RequestedBackupRoot {
    Resolved(PathBuf),
    UndefinedVariable(String),
}

#[command]
pub async fn change_savedata_backup_root(
    db: State<'_, DatabaseConnection>,
    new_path: String,
) -> Result<SavedataBackupRootMigrationResult, String> {
    let _operation_guard = acquire_savedata_backup_operation_lock().await;
    crate::backup::common::ensure_database_backup_available()?;
    let settings = db.get_settings().await?;

    let configured_new_path = (!new_path.trim().is_empty()).then(|| new_path.trim().to_owned());
    let target = resolve_requested_backup_root(configured_new_path.as_deref())?;
    let source = resolve_requested_backup_root(settings.save_root_path_value())?;
    let prepared = tokio::task::spawn_blocking(move || {
        if let RequestedBackupRoot::Resolved(path) = &target {
            ensure_safe_existing_ancestors(path)?;
        }
        let source = match source {
            RequestedBackupRoot::Resolved(path) => path,
            RequestedBackupRoot::UndefinedVariable(variable) => {
                return Ok(MigrationPlan::Skip(format!(
                    "旧备份目录的环境变量未定义: {variable}"
                )));
            }
        };
        let files = collect_archives(&source)
            .map_err(|error| format!("检查旧备份目录 {} 失败: {error}", source.display()))?;
        match target {
            RequestedBackupRoot::UndefinedVariable(variable) => {
                let reason = format!("存档备份根目录解析失败: 环境变量未定义: {variable}");
                if files.is_empty() {
                    Ok(MigrationPlan::Skip(reason))
                } else {
                    Err(reason)
                }
            }
            RequestedBackupRoot::Resolved(path) => {
                prepare_backup_migration(source, path, files).map(MigrationPlan::Ready)
            }
        }
    })
    .await
    .map_err(|error| format!("准备存档备份目录迁移失败: {error}"))?
    .map_err(|error| format!("存档备份目录迁移失败，配置未切换: {error}"))?;
    let prepared = match prepared {
        MigrationPlan::Ready(prepared) => prepared,
        MigrationPlan::Skip(reason) => {
            return save_without_migration(
                db.inner(),
                settings.save_root_path,
                configured_new_path,
                reason,
            )
            .await;
        }
    };
    if let Err(error) =
        SettingsRepository::update_save_root_path(db.inner(), configured_new_path.clone()).await
    {
        let message = format!("保存新的存档备份路径失败: {error}");
        return Err(
            tokio::task::spawn_blocking(move || prepared.rollback(message))
                .await
                .map_err(|error| format!("回滚新备份目录任务失败: {error}"))?,
        );
    }
    if prepared.files.is_empty() {
        return Ok(completed_migration_result(
            settings.save_root_path,
            configured_new_path,
            "没有需要迁移的历史存档备份，已更新配置",
        ));
    }
    let reported_old_path = prepared.source.clone();
    let cleanup_result = tokio::task::spawn_blocking(move || prepared.cleanup_source())
        .await
        .map_err(|error| error.to_string())
        .and_then(|result| result);
    match cleanup_result {
        Ok(()) => Ok(completed_migration_result(
            Some(reported_old_path.to_string_lossy().into_owned()),
            configured_new_path,
            "存档备份目录迁移完成，配置已更新",
        )),
        Err(error) => Ok(SavedataBackupRootMigrationResult {
            status: SavedataBackupMigrationStatus::SavedWithWarning,
            old_path: Some(reported_old_path.to_string_lossy().into_owned()),
            new_path: configured_new_path,
            message: format!("配置已更新，但旧备份目录清理不完整: {error}"),
            failures: vec![migration_failure(
                Some(&reported_old_path),
                None,
                format!("删除旧备份目录失败: {error}"),
            )],
            residue_path: Some(reported_old_path.to_string_lossy().into_owned()),
        }),
    }
}

async fn save_without_migration(
    db: &DatabaseConnection,
    old_configured_path: Option<String>,
    new_path: Option<String>,
    reason: String,
) -> Result<SavedataBackupRootMigrationResult, String> {
    let old_path = configured_backup_path_for_message(old_configured_path.as_deref());
    SettingsRepository::update_save_root_path(db, new_path.clone())
        .await
        .map_err(|error| format!("保存新的存档备份路径失败: {error}"))?;
    log::warn!(
        "存档备份目录已更新但未迁移旧备份 old_path={} new_path={} reason={}",
        old_path.as_deref().unwrap_or("<default>"),
        new_path.as_deref().unwrap_or("<default>"),
        reason
    );
    Ok(SavedataBackupRootMigrationResult {
        status: SavedataBackupMigrationStatus::SavedWithWarning,
        old_path,
        new_path,
        message: reason,
        failures: Vec::new(),
        residue_path: None,
    })
}

fn configured_backup_path_for_message(configured_path: Option<&str>) -> Option<String> {
    resolve_configured_backup_root(configured_path)
        .ok()
        .map(|path| path.to_string_lossy().into_owned())
        .or_else(|| configured_path.map(ToOwned::to_owned))
}

pub(crate) fn resolve_configured_backup_root(
    configured_path: Option<&str>,
) -> Result<PathBuf, String> {
    match configured_path {
        Some(path) => reina_path::resolve_user_path(path)
            .map_err(|error| format!("存档备份根目录解析失败: {error}")),
        None => reina_path::get_default_savedata_backup_path(),
    }
}

fn resolve_requested_backup_root(
    configured_path: Option<&str>,
) -> Result<RequestedBackupRoot, String> {
    match configured_path {
        Some(path) => match reina_path::resolve_user_path(path) {
            Ok(path) => Ok(RequestedBackupRoot::Resolved(path)),
            Err(reina_path::PathResolveError::UndefinedVariable(variable)) => {
                Ok(RequestedBackupRoot::UndefinedVariable(variable))
            }
            Err(error) => Err(format!("存档备份根目录解析失败: {error}")),
        },
        None => reina_path::get_default_savedata_backup_path().map(RequestedBackupRoot::Resolved),
    }
}

fn completed_migration_result(
    old_path: Option<String>,
    new_path: Option<String>,
    message: &str,
) -> SavedataBackupRootMigrationResult {
    SavedataBackupRootMigrationResult {
        status: SavedataBackupMigrationStatus::Completed,
        old_path,
        new_path,
        message: message.to_string(),
        failures: Vec::new(),
        residue_path: None,
    }
}

fn migration_failure(
    source_path: Option<&Path>,
    target_path: Option<&Path>,
    message: impl Into<String>,
) -> SavedataBackupMigrationFailure {
    SavedataBackupMigrationFailure {
        source_path: source_path.map(|path| path.to_string_lossy().into_owned()),
        target_path: target_path.map(|path| path.to_string_lossy().into_owned()),
        message: message.into(),
    }
}

pub(crate) async fn resolve_savedata_backup_root(
    db: &DatabaseConnection,
) -> Result<PathBuf, String> {
    let settings = db.get_settings().await?;
    resolve_configured_backup_root(settings.save_root_path_value())
}

fn is_uuid(name: &str) -> bool {
    crate::entity::identity::parse(name).is_ok_and(|id| id.to_string() == name)
}

fn check_file(path: &Path) -> Result<(), String> {
    ensure_safe_existing_ancestors(path.parent().ok_or("缺少备份父目录")?)?;
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| format!("检查归档 {} 失败: {error}", path.display()))?;
    reject_path_redirector(&metadata, path)?;
    if !metadata.is_file() {
        return Err(format!("备份路径不是普通文件: {}", path.display()));
    }
    Ok(())
}

// 自定义根目录可能包含用户的其他文件，只收集已知布局的归档。
fn collect_archives(root: &Path) -> io::Result<BTreeSet<PathBuf>> {
    ensure_safe_existing_ancestors(root).map_err(io::Error::other)?;
    let mut files = BTreeSet::new();
    if !root.try_exists()? {
        // 只有盘符或共享根可访问时，才能把缺少的目录视为没有备份。
        resolve_for_overlap(root).map_err(io::Error::other)?;
        return Ok(files);
    }
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let filename = entry.file_name();
        let Some(name) = filename.to_str() else {
            continue;
        };
        if !is_uuid(name) {
            continue;
        }
        ensure_safe_existing_ancestors(&entry.path()).map_err(io::Error::other)?;
        for archive in fs::read_dir(entry.path())? {
            let archive = archive?;
            let filename = archive.file_name();
            let Some(file) = filename.to_str() else {
                continue;
            };
            if is_backup_name(file) {
                check_file(&archive.path()).map_err(io::Error::other)?;
                files.insert(Path::new(name).join(file));
            }
        }
    }
    Ok(files)
}

#[derive(Debug)]
struct PreparedMigration {
    source: PathBuf,
    target: PathBuf,
    files: BTreeSet<PathBuf>,
    created_files: Vec<PathBuf>,
    created_dirs: Vec<PathBuf>,
}

impl PreparedMigration {
    fn verify(&self, file: &Path) -> Result<(), String> {
        let source = self.source.join(file);
        let target = self.target.join(file);
        check_file(&source)?;
        check_file(&target)?;
        if !files_equal(&source, &target)
            .map_err(|error| format!("校验 {} 失败: {error}", target.display()))?
        {
            return Err(format!("目标归档内容不一致: {}", target.display()));
        }
        Ok(())
    }

    fn copy_files(&mut self) -> io::Result<()> {
        if !self.target.try_exists()? {
            fs::create_dir_all(&self.target)?;
            self.created_dirs.push(self.target.clone());
        }
        for file in &self.files {
            let target = self.target.join(file);
            let parent = target.parent().unwrap();
            ensure_safe_existing_ancestors(parent).map_err(io::Error::other)?;
            if !parent.try_exists()? {
                fs::create_dir(parent)?;
                self.created_dirs.push(parent.to_owned());
            }
            let source = self.source.join(file);
            check_file(&source).map_err(io::Error::other)?;
            let mut input = fs::File::open(&source)?;
            let mut output = fs::File::create_new(&target)?;
            self.created_files.push(target);
            io::copy(&mut input, &mut output)?;
            output.sync_all()?;
        }
        Ok(())
    }

    fn rollback(self, mut message: String) -> String {
        for path in self.created_files {
            if let Err(error) =
                check_file(&path).and_then(|_| fs::remove_file(&path).map_err(|e| e.to_string()))
            {
                message.push_str(&format!("；回滚 {} 失败: {error}", path.display()));
            }
        }
        for path in self.created_dirs.into_iter().rev() {
            if let Err(error) = ensure_safe_existing_ancestors(&path)
                .and_then(|_| fs::remove_dir(&path).map_err(|e| e.to_string()))
            {
                message.push_str(&format!("；回滚 {} 失败: {error}", path.display()));
            }
        }
        message
    }

    fn cleanup_source(self) -> Result<(), String> {
        let mut dirs = BTreeSet::new();
        for file in &self.files {
            self.verify(file)?;
            let path = self.source.join(file);
            fs::remove_file(&path)
                .map_err(|error| format!("删除旧归档 {} 失败: {error}", path.display()))?;
            dirs.insert(path.parent().unwrap().to_owned());
        }
        dirs.insert(self.source);
        for dir in dirs.into_iter().rev() {
            ensure_safe_existing_ancestors(&dir)?;
            if let Err(error) = fs::remove_dir(&dir)
                && error.kind() != io::ErrorKind::DirectoryNotEmpty
            {
                return Err(format!("删除旧目录 {} 失败: {error}", dir.display()));
            }
        }
        Ok(())
    }
}

fn prepare_backup_migration(
    source: PathBuf,
    target: PathBuf,
    files: BTreeSet<PathBuf>,
) -> Result<PreparedMigration, String> {
    ensure_safe_existing_ancestors(&target)?;
    let mut prepared = PreparedMigration {
        source,
        target,
        files,
        created_files: Vec::new(),
        created_dirs: Vec::new(),
    };
    let target = resolve_for_overlap(&prepared.target)?;
    if prepared.files.is_empty() {
        return Ok(prepared);
    }
    let source = resolve_for_overlap(&prepared.source)?;
    if same_path(&source, &target) {
        prepared.files.clear();
        return Ok(prepared);
    }
    let nested = source.parent().is_some_and(|path| same_path(path, &target));
    if paths_overlap(&source, &target)
        && (!nested
            || prepared
                .files
                .iter()
                .any(|file| is_path_prefix(&source, &target.join(file))))
    {
        return Err("新旧备份目录存在不受支持的父子重叠关系".into());
    }
    let reuse =
        has_verified_layout(&prepared, nested).map_err(|e| format!("检查目标备份目录失败: {e}"))?;
    if !reuse && let Err(error) = prepared.copy_files() {
        return Err(prepared.rollback(format!("复制备份失败: {error}")));
    }
    for file in &prepared.files {
        if let Err(error) = prepared.verify(file) {
            return Err(prepared.rollback(error));
        }
    }
    Ok(prepared)
}

// 允许重试上次已完成复制的迁移，目标中多余的文件也视为冲突。
fn has_verified_layout(prepared: &PreparedMigration, nested: bool) -> io::Result<bool> {
    if !prepared.target.try_exists()? {
        return Ok(false);
    }
    let mut count = 0;
    let conflict = || io::Error::other("目标目录须为空、仅包含原备份目录，或已包含完整副本");
    for entry in fs::read_dir(&prepared.target)? {
        let entry = entry?;
        if nested && same_path(&entry.path(), &prepared.source) {
            continue;
        }
        let name = PathBuf::from(entry.file_name());
        if prepared.files.contains(&name) {
            count += 1;
        } else if prepared
            .files
            .range(name.clone()..)
            .next()
            .is_some_and(|file| file.starts_with(&name))
        {
            ensure_safe_existing_ancestors(&entry.path()).map_err(io::Error::other)?;
            let previous = count;
            for child in fs::read_dir(entry.path())? {
                if !prepared.files.contains(&name.join(child?.file_name())) {
                    return Err(conflict());
                }
                count += 1;
            }
            if previous == count {
                return Err(conflict());
            }
        } else {
            return Err(conflict());
        }
    }
    if count != 0 && count != prepared.files.len() {
        return Err(conflict());
    }
    Ok(count != 0)
}

fn resolve_for_overlap(path: &Path) -> Result<PathBuf, String> {
    let mut current = path.to_path_buf();
    let mut suffix = Vec::<OsString>::new();
    loop {
        match fs::canonicalize(&current) {
            Ok(mut resolved) => {
                for component in suffix.iter().rev() {
                    resolved.push(component);
                }
                return Ok(resolved);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let Some(name) = current.file_name() else {
                    return Err(format!("无法解析路径: {}", path.display()));
                };
                suffix.push(name.to_os_string());
                if !current.pop() {
                    return Err(format!("无法解析路径: {}", path.display()));
                }
            }
            Err(error) => return Err(format!("{}: {error}", path.display())),
        }
    }
}

fn paths_overlap(left: &Path, right: &Path) -> bool {
    is_path_prefix(left, right) || is_path_prefix(right, left)
}

fn same_path(left: &Path, right: &Path) -> bool {
    let left_components = left.components().collect::<Vec<_>>();
    let right_components = right.components().collect::<Vec<_>>();
    left_components.len() == right_components.len()
        && left_components
            .iter()
            .zip(right_components.iter())
            .all(|(left, right)| components_equal(left, right))
}

fn is_path_prefix(prefix: &Path, path: &Path) -> bool {
    let prefix_components = prefix.components().collect::<Vec<_>>();
    let path_components = path.components().collect::<Vec<_>>();
    prefix_components.len() <= path_components.len()
        && prefix_components
            .iter()
            .zip(path_components.iter())
            .all(|(left, right)| components_equal(left, right))
}

fn components_equal(left: &Component<'_>, right: &Component<'_>) -> bool {
    #[cfg(windows)]
    {
        left.as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&right.as_os_str().to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        left == right
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const GAME: &str = "01940ec8-b12d-78fb-8166-198f1759d401";
    const ARCHIVE: &str = "20261224_112233Z.7z";

    fn prepare(source: &Path, target: &Path) -> Result<PreparedMigration, String> {
        prepare_backup_migration(
            source.to_owned(),
            target.to_owned(),
            collect_archives(source).map_err(|error| error.to_string())?,
        )
    }

    #[test]
    fn moves_only_recognized_archives_and_preserves_unrelated_files() {
        let root = std::env::temp_dir().join(Uuid::now_v7().to_string());
        let source = root.join("custom");
        let target = root.join("target");
        let archives = [
            format!("{GAME}/{ARCHIVE}"),
            format!("{GAME}/v1_20251219_054139Z.7z"),
        ];
        let unrelated = [
            "keep.txt",
            "photos/user.7z",
            "game_1/private.7z",
            &format!("{GAME}.7z"),
            &format!("game_{GAME}/savedata_v2_old.7z"),
            &format!("{GAME}/other.7z"),
        ];
        for file in archives.iter().map(String::as_str).chain(unrelated) {
            let path = source.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, file).unwrap();
        }
        prepare(&source, &target).unwrap().cleanup_source().unwrap();
        for file in archives {
            assert!(!source.join(&file).exists());
            assert_eq!(fs::read_to_string(target.join(&file)).unwrap(), file);
        }
        for file in unrelated {
            assert_eq!(fs::read_to_string(source.join(file)).unwrap(), file);
            assert!(!target.join(file).exists());
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn protects_existing_files_and_rolls_back_only_new_copies() {
        let root = std::env::temp_dir().join(Uuid::now_v7().to_string());
        let source = root.join("backups");
        let file = Path::new(GAME).join(ARCHIVE);
        fs::create_dir_all(source.join(GAME)).unwrap();
        fs::write(source.join(&file), b"save").unwrap();
        assert!(prepare(&source, &source.join("child")).is_err());
        fs::write(root.join("keep"), b"keep").unwrap();
        assert!(prepare(&source, &root).is_err());
        assert_eq!(fs::read(root.join("keep")).unwrap(), b"keep");
        fs::remove_file(root.join("keep")).unwrap();
        let prepared = prepare(&source, &root).unwrap();
        assert_eq!(prepared.rollback("fail".into()), "fail");
        assert!(!root.join(GAME).exists());
        assert!(source.join(&file).exists());
        prepare(&source, &root).unwrap();
        prepare(&source, &root).unwrap().rollback("fail".into());
        assert_eq!(fs::read(root.join(&file)).unwrap(), b"save");
        fs::write(root.join(&file), b"diff").unwrap();
        assert!(prepare(&source, &root).is_err());
        assert_eq!(fs::read(root.join(&file)).unwrap(), b"diff");
        assert_eq!(fs::read(source.join(&file)).unwrap(), b"save");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn changed_source_survives_cleanup() {
        let root = std::env::temp_dir().join(Uuid::now_v7().to_string());
        let source = root.join("source");
        let target = root.join("target");
        fs::create_dir_all(source.join(GAME)).unwrap();
        let archive = source.join(GAME).join(ARCHIVE);
        fs::write(&archive, b"save").unwrap();
        let prepared = prepare(&source, &target).unwrap();
        fs::write(&archive, b"edit").unwrap();
        assert!(prepared.cleanup_source().is_err());
        assert_eq!(fs::read(&archive).unwrap(), b"edit");
        assert_eq!(fs::read(target.join(GAME).join(ARCHIVE)).unwrap(), b"save");
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn rejects_redirected_game_directories() {
        let root = std::env::temp_dir().join(Uuid::now_v7().to_string());
        fs::create_dir_all(root.join("other")).unwrap();
        std::os::unix::fs::symlink(root.join("other"), root.join(GAME)).unwrap();
        assert!(collect_archives(&root).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_invalid_requested_backup_root_syntax() {
        assert!(resolve_requested_backup_root(Some("relative/path")).is_err());
    }

    #[test]
    fn distinguishes_an_undefined_variable_from_invalid_paths() {
        #[cfg(target_os = "windows")]
        let path = r"%REINA_TEST_UNDEFINED_BACKUP_ROOT%\backups";
        #[cfg(not(target_os = "windows"))]
        let path = "$REINA_TEST_UNDEFINED_BACKUP_ROOT/backups";

        assert!(matches!(
            resolve_requested_backup_root(Some(path)),
            Ok(RequestedBackupRoot::UndefinedVariable(variable))
                if variable == "REINA_TEST_UNDEFINED_BACKUP_ROOT"
        ));
    }
}
