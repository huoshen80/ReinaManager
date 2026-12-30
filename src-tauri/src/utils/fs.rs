#[cfg(target_os = "windows")]
use crate::utils::command_ext::CommandGuiExt;

use serde::Serialize;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use tauri::command;

#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct PortableModeResult {
    pub is_portable: bool,
}

#[derive(Debug, Serialize)]
pub struct UserPathInspection {
    pub resolved_path: String,
    pub kind: UserPathKind,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UserPathKind {
    File,
    Directory,
    Missing,
    Other,
}

#[derive(Debug, Serialize)]
pub struct UserPathCommandError {
    pub code: String,
    pub message: String,
    pub detail: String,
}

impl From<reina_path::PathResolveError> for UserPathCommandError {
    fn from(error: reina_path::PathResolveError) -> Self {
        Self {
            code: error.code().to_string(),
            message: error.to_string(),
            detail: error.to_string(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct DroppedLocalPathResult {
    pub kind: DroppedLocalPathKind,
    pub path: Option<String>,
    pub directory: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DroppedLocalPathKind {
    Executable,
    SingleExecutable,
    MultipleExecutables,
    NoExecutable,
    Invalid,
}

const LOCAL_EXECUTABLE_EXTENSIONS: &[&str] = &["exe", "bat", "cmd"];

/// 清洗并校验游戏安装根目录，确保任务和默认设置使用相同规则。
pub fn normalize_install_root_path(value: &str) -> Result<PathBuf, String> {
    reina_path::resolve_user_path(value).map_err(|error| error.to_string())
}

/// 校验用户配置路径，但保留尚未在当前机器定义的变量表达式。
pub fn validate_configured_user_path(value: &str) -> Result<(), String> {
    match reina_path::resolve_user_path(value) {
        Ok(_) | Err(reina_path::PathResolveError::UndefinedVariable(_)) => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

/// 解析游戏存档路径，支持在提供游戏目录时展开 `%GAMEDIR%` / `$GAMEDIR`。
pub fn resolve_game_save_path(
    save_path: &str,
    game_dir: Option<&str>,
) -> Result<PathBuf, reina_path::PathResolveError> {
    let resolved_game_dir = game_dir
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .and_then(|value| reina_path::resolve_user_path(value).ok())
        .map(|path| path.to_string_lossy().into_owned());
    match resolved_game_dir.as_deref() {
        Some(dir) => reina_path::resolve_user_path_with_overrides(save_path, &[("GAMEDIR", dir)]),
        None => reina_path::resolve_user_path(save_path),
    }
}

#[command]
pub async fn fold_savedata_path(path: String, game_dir: Option<String>) -> String {
    let resolved_game_dir = game_dir
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .and_then(|value| reina_path::resolve_user_path(value).ok())
        .map(|dir| dir.to_string_lossy().into_owned());
    match resolved_game_dir.as_deref() {
        Some(dir) => reina_path::fold_user_path(&path, &[("GAMEDIR", dir)]),
        None => reina_path::fold_user_path(&path, &[]),
    }
}

#[command]
pub async fn inspect_user_path(
    path: String,
    game_dir: Option<String>,
) -> Result<UserPathInspection, UserPathCommandError> {
    let resolved = resolve_game_save_path(&path, game_dir.as_deref())?;
    let resolved_path = resolved.to_string_lossy().into_owned();
    let error_path = resolved_path.clone();
    let kind = tokio::task::spawn_blocking(move || match fs::metadata(&resolved) {
        Ok(metadata) if metadata.is_file() => Ok(UserPathKind::File),
        Ok(metadata) if metadata.is_dir() => Ok(UserPathKind::Directory),
        Ok(_) => Ok(UserPathKind::Other),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(UserPathKind::Missing),
        Err(error) => Err(UserPathCommandError {
            code: "path_inspection_failed".to_string(),
            message: "无法读取路径状态".to_string(),
            detail: format!("{error_path}: {error}"),
        }),
    })
    .await
    .map_err(|error| UserPathCommandError {
        code: "path_inspection_failed".to_string(),
        message: "无法读取路径状态".to_string(),
        detail: error.to_string(),
    })??;
    Ok(UserPathInspection {
        resolved_path,
        kind,
    })
}

/// 校验跨协议、压缩包和数据库共用的安全相对文件路径。
pub fn validate_safe_relative_path(value: &str) -> Result<(), String> {
    if value.is_empty() || value.contains('\0') || value.starts_with(['/', '\\']) {
        return Err("路径必须是安全相对路径".to_string());
    }
    let normalized = value.replace('\\', "/");
    if normalized
        .split('/')
        .any(|part| part.is_empty() || matches!(part, "." | "..") || part.contains(':'))
    {
        return Err("路径包含不安全组件".to_string());
    }
    if Path::new(&normalized)
        .components()
        .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err("路径包含不安全组件".to_string());
    }
    Ok(())
}

/// 校验游戏启动程序字段，只允许保存单个文件名。
pub fn validate_executable_name(value: &str) -> Result<(), String> {
    let mut components = Path::new(value).components();
    let is_single_file_name = matches!(components.next(), Some(Component::Normal(_)))
        && components.next().is_none()
        && !value.contains(['/', '\\']);
    if !is_single_file_name {
        return Err("executable 必须是单个文件名，不能包含路径".to_string());
    }
    Ok(())
}

fn is_supported_local_executable(path: &Path) -> bool {
    path.extension().is_some_and(|ext| {
        LOCAL_EXECUTABLE_EXTENSIONS
            .iter()
            .any(|expected| ext.eq_ignore_ascii_case(expected))
    })
}

/// 打开目录
///
/// # Arguments
///
/// * `dir_path` - 要打开的目录路径
///
/// # Returns
///
/// 操作结果
#[command]
pub async fn open_directory(dir_path: String) -> Result<(), String> {
    let open_path = reina_path::resolve_user_path(&dir_path).map_err(|error| error.to_string())?;
    if !open_path.is_dir() {
        return Err(format!("目录不存在或不是文件夹: {}", open_path.display()));
    }

    #[cfg(target_os = "windows")]
    {
        // Windows Explorer 在某些情况下对反斜杠的处理更稳定
        // 虽然 Windows 系统本身支持正斜杠，但 Explorer 更喜欢原生的反斜杠格式
        let normalized_path = open_path.to_string_lossy().replace('/', "\\");

        let result = Command::new("explorer")
            .arg(&normalized_path)
            .gui_safe()
            .spawn();

        match result {
            Ok(_) => Ok(()),
            Err(e) => {
                let fallback_result = Command::new("cmd")
                    .args(["/c", "start", "", &normalized_path])
                    .gui_safe()
                    .spawn();

                match fallback_result {
                    Ok(_) => Ok(()),
                    Err(e2) => Err(format!(
                        "无法打开目录 '{}': explorer 失败 ({}), cmd 备用方案也失败 ({})",
                        open_path.display(),
                        e,
                        e2
                    )),
                }
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        let result = Command::new("xdg-open").arg(&open_path).spawn();

        match result {
            Ok(_) => Ok(()),
            Err(e) => Err(format!("无法打开目录 '{}': {}", open_path.display(), e)),
        }
    }
}

/// 单文件存档打开其所在目录；存档已丢失时仍允许用户查看父目录。
#[command]
pub async fn open_savedata_location(
    save_path: String,
    game_dir: Option<String>,
) -> Result<(), String> {
    let path = resolve_game_save_path(&save_path, game_dir.as_deref())
        .map_err(|error| error.to_string())?;
    let location = match fs::metadata(&path) {
        Ok(metadata) if metadata.is_dir() => path.as_path(),
        Ok(metadata) if metadata.is_file() => path
            .parent()
            .ok_or_else(|| "无法确定存档所在目录".to_string())?,
        Ok(_) => return Err("存档位置不是普通文件或目录".to_string()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => path
            .parent()
            .ok_or_else(|| "无法确定存档所在目录".to_string())?,
        Err(error) => return Err(format!("读取存档位置失败: {error}")),
    };
    open_directory(location.to_string_lossy().into_owned()).await
}

#[command]
pub async fn resolve_dropped_local_path(
    dropped_path: String,
) -> Result<DroppedLocalPathResult, String> {
    tokio::task::spawn_blocking(move || {
        let path = PathBuf::from(&dropped_path);
        if !path.is_absolute() {
            return Err("拖拽路径必须是绝对路径".to_string());
        }
        let metadata =
            fs::metadata(&path).map_err(|e| format!("无法读取路径 '{}': {}", dropped_path, e))?;

        if metadata.is_dir() {
            let mut executable_count = 0;
            let mut first_executable = None;
            for entry in fs::read_dir(&path).map_err(|e| format!("读取目录失败: {}", e))? {
                let entry = entry.map_err(|e| format!("读取目录项失败: {}", e))?;
                let entry_path = entry.path();
                if entry_path.is_file() && is_supported_local_executable(&entry_path) {
                    executable_count += 1;
                    if first_executable.is_none() {
                        first_executable = Some(entry_path.to_string_lossy().to_string());
                    }
                    if executable_count == 2 {
                        break;
                    }
                }
            }

            return match executable_count {
                0 => Ok(DroppedLocalPathResult {
                    kind: DroppedLocalPathKind::NoExecutable,
                    path: None,
                    directory: Some(path.to_string_lossy().into_owned()),
                }),
                1 => Ok(DroppedLocalPathResult {
                    kind: DroppedLocalPathKind::SingleExecutable,
                    path: first_executable,
                    directory: Some(path.to_string_lossy().into_owned()),
                }),
                _ => Ok(DroppedLocalPathResult {
                    kind: DroppedLocalPathKind::MultipleExecutables,
                    path: None,
                    directory: Some(path.to_string_lossy().into_owned()),
                }),
            };
        }

        if metadata.is_file() && is_supported_local_executable(&path) {
            return Ok(DroppedLocalPathResult {
                kind: DroppedLocalPathKind::Executable,
                path: Some(path.to_string_lossy().into_owned()),
                directory: path
                    .parent()
                    .filter(|parent| !parent.as_os_str().is_empty())
                    .map(|parent| parent.to_string_lossy().to_string()),
            });
        }

        Ok(DroppedLocalPathResult {
            kind: DroppedLocalPathKind::Invalid,
            path: None,
            directory: path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .map(|parent| parent.to_string_lossy().to_string()),
        })
    })
    .await
    .map_err(|e| format!("解析拖拽路径任务失败: {}", e))?
}

/// 判断当前是否为便携模式
#[command]
pub fn is_portable_mode() -> PortableModeResult {
    PortableModeResult {
        is_portable: reina_path::is_portable_mode(),
    }
}

// ==================== 数据迁移相关文件操作 ====================

/// 移动单个文件（剪切操作）
///
/// 优先使用 fs::rename，失败则使用 copy + remove
/// 如果目标文件已存在，会先尝试删除后重试
///
/// **跨盘策略**：对于跨盘符场景，先完整复制文件，成功后再删除源文件
pub fn move_file(from: &Path, to: &Path) -> Result<(), String> {
    // 确保目标目录存在
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建目标目录失败: {}", e))?;
    }

    // 尝试使用 rename（性能最好，适用于同盘符）
    match fs::rename(from, to) {
        Ok(_) => {
            log::debug!("已移动文件(rename): {} -> {}", from.display(), to.display());
            Ok(())
        }
        Err(_) => {
            // rename 失败（可能跨盘符或目标文件已存在）
            // 策略：先复制，成功后再删除源文件

            // 如果目标文件已存在，先尝试删除
            if to.exists() {
                log::warn!("目标文件已存在，尝试删除: {}", to.display());
                fs::remove_file(to)
                    .map_err(|e| format!("无法删除已存在的目标文件 {}: {}", to.display(), e))?;
            }

            // 复制文件
            fs::copy(from, to).map_err(|e| format!("复制文件失败: {}", e))?;

            // 复制成功，删除源文件
            fs::remove_file(from).map_err(|e| format!("删除源文件失败: {}", e))?;

            log::debug!(
                "已移动文件(copy+remove): {} -> {}",
                from.display(),
                to.display()
            );
            Ok(())
        }
    }
}

/// 递归移动目录（剪切操作）
///
/// 优先使用 fs::rename (性能最好)，失败则使用 copy + remove
///
/// **跨盘策略**：
/// 1. 先尝试 rename（同盘符时最快）
/// 2. rename 失败则使用分步骤策略：
///    - 第一阶段：复制所有文件到目标位置（记录错误但继续尝试）
///    - 第二阶段：如果复制全部成功，才删除源目录
///    - 如果有任何错误，保留源文件，返回错误信息
///    - **不会清理目标目录**，避免删除已成功复制的文件
///
/// # Arguments
/// * `from` - 源目录
/// * `to` - 目标目录
///
/// # Returns
/// * `Result<usize, String>` - 成功移动的文件数量或错误消息
#[allow(dead_code)]
pub fn move_dir_recursive(from: &Path, to: &Path) -> Result<usize, String> {
    // 尝试使用 rename（同盘符时性能最好）
    match fs::rename(from, to) {
        Ok(_) => {
            // rename 成功，统计文件数量
            let count = count_files_in_dir(to).unwrap_or(0);
            log::debug!(
                "已移动目录(rename): {} -> {} ({} 个文件)",
                from.display(),
                to.display(),
                count
            );
            Ok(count)
        }
        Err(_) => {
            // rename 失败，可能是跨盘符
            log::debug!(
                "rename 失败，使用分步骤复制策略: {} -> {}",
                from.display(),
                to.display()
            );

            // 第一阶段：复制所有文件到目标位置（收集错误但继续）
            let mut copy_errors = Vec::new();
            let copied_count = match copy_dir_with_error_collection(from, to, &mut copy_errors) {
                Ok(count) => count,
                Err(e) => {
                    // 复制过程中出现致命错误
                    return Err(format!(
                        "目录复制失败: {}\n注意: 源目录保持不变，目标目录可能包含部分文件",
                        e
                    ));
                }
            };

            // 检查是否有错误
            if !copy_errors.is_empty() {
                // 有文件复制失败，不删除源目录，也不清理目标目录
                let error_summary = copy_errors.join("\n");
                return Err(format!(
                    "目录复制部分失败（已复制 {} 个文件）：\n{}\n\n注意: 源目录保持不变，目标目录包含部分文件，请解决问题后重试",
                    copied_count, error_summary
                ));
            }

            // 第二阶段：所有文件复制成功，删除源目录
            fs::remove_dir_all(from).map_err(|e| {
                format!(
                    "所有文件已复制到目标位置，但删除源目录失败: {}\n源目录: {}\n目标目录: {}\n请手动删除源目录",
                    e,
                    from.display(),
                    to.display()
                )
            })?;

            log::debug!(
                "已移动目录(copy+remove): {} -> {} ({} 个文件)",
                from.display(),
                to.display(),
                copied_count
            );

            Ok(copied_count)
        }
    }
}

/// 递归复制目录（带错误收集）
///
/// 此函数会尝试复制所有文件，遇到错误时不会立即停止，
/// 而是记录错误并继续处理其他文件。
///
/// # Returns
/// * `Result<usize, String>` - 成功复制的文件数量或致命错误
#[allow(dead_code)]
fn copy_dir_with_error_collection(
    from: &Path,
    to: &Path,
    errors: &mut Vec<String>,
) -> Result<usize, String> {
    let mut copied_count = 0;

    // 确保目标目录存在
    if let Err(e) = fs::create_dir_all(to) {
        return Err(format!("创建目标目录失败: {}", e));
    }

    // 遍历源目录
    let entries = fs::read_dir(from).map_err(|e| format!("读取源目录失败: {}", e))?;

    for entry in entries {
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                errors.push(format!("读取目录项失败: {}", e));
                continue;
            }
        };

        let entry_path = entry.path();
        let file_name = entry.file_name();
        let target_path = to.join(&file_name);

        if entry_path.is_dir() {
            // 递归复制子目录
            match copy_dir_with_error_collection(&entry_path, &target_path, errors) {
                Ok(count) => copied_count += count,
                Err(e) => {
                    errors.push(format!(
                        "复制子目录 {} 失败: {}",
                        file_name.to_string_lossy(),
                        e
                    ));
                }
            }
        } else {
            // 复制文件
            match fs::copy(&entry_path, &target_path) {
                Ok(_) => {
                    copied_count += 1;
                    log::debug!(
                        "已复制文件: {} -> {}",
                        entry_path.display(),
                        target_path.display()
                    );
                }
                Err(e) => {
                    errors.push(format!(
                        "复制文件 {} 失败: {}",
                        file_name.to_string_lossy(),
                        e
                    ));
                }
            }
        }
    }

    Ok(copied_count)
}

/// 统计目录中的文件数量（递归）
#[allow(dead_code)]
fn count_files_in_dir(dir: &Path) -> Result<usize, String> {
    let mut count = 0;

    if !dir.exists() {
        return Ok(0);
    }

    for entry in fs::read_dir(dir).map_err(|e| format!("读取目录失败: {}", e))? {
        let entry = entry.map_err(|e| format!("读取目录项失败: {}", e))?;
        let entry_path = entry.path();

        if entry_path.is_dir() {
            count += count_files_in_dir(&entry_path)?;
        } else {
            count += 1;
        }
    }

    Ok(count)
}

#[command]
pub async fn copy_file(src: String, dst: String) -> Result<(), String> {
    let src_path = Path::new(&src);
    let dst_path = Path::new(&dst);

    if !src_path.exists() {
        return Err(format!("源文件不存在: {}", src));
    }

    if let Some(parent) = dst_path.parent()
        && !parent.exists()
    {
        fs::create_dir_all(parent).map_err(|e| format!("无法创建目标目录的父目录: {}", e))?;
    }
    fs::copy(src_path, dst_path).map_err(|e| format!("无法复制文件: {}", e))?;
    Ok(())
}

/// 删除文件
#[command]
pub async fn delete_file(file_path: String) -> Result<(), String> {
    let path = Path::new(&file_path);
    if !path.exists() {
        return Ok(()); // 文件不存在，视为成功
    }

    fs::remove_file(path).map_err(|e| format!("无法删除文件: {}", e))?;
    Ok(())
}

#[command]
pub async fn save_export_file(
    window: tauri::WebviewWindow,
    request: tauri::ipc::Request<'_>,
) -> Result<bool, String> {
    use tauri_plugin_dialog::DialogExt;

    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("导出文件内容无效".into());
    };
    let extension = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if bytes.starts_with(b"<!doctype html>") {
        "html"
    } else {
        return Err("不支持的导出文件格式".into());
    };
    let stem = request
        .headers()
        .get("x-file-stem")
        .and_then(|v| v.to_str().ok())
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 100
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        })
        .ok_or("导出文件名无效")?;
    let dialog = window
        .dialog()
        .file()
        .set_parent(&window)
        .set_file_name(format!("{stem}.{extension}"))
        .add_filter(extension.to_uppercase(), &[extension]);
    let Some(file) = dialog.blocking_save_file() else {
        return Ok(false);
    };
    let path = file.into_path().map_err(|e| e.to_string())?;
    write_export_file(&path, extension, bytes).await?;
    Ok(true)
}

async fn write_export_file(path: &Path, extension: &str, bytes: &[u8]) -> Result<(), String> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
    {
        return Err("文件扩展名与导出格式不符".into());
    }
    // 在同一目录写完再替换，磁盘写满时保留原文件。
    let temp = path.with_file_name(format!(".{}.part", uuid::Uuid::now_v7()));
    let result = async {
        tokio::fs::write(&temp, bytes).await?;
        tokio::fs::rename(&temp, path).await
    }
    .await;
    if let Err(error) = result {
        let _ = tokio::fs::remove_file(temp).await;
        return Err(error.to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::validate_configured_user_path;

    #[tokio::test]
    async fn export_file_replaces_only_matching_files_and_cleans_up_failed_writes() {
        let dir = std::env::temp_dir().join(uuid::Uuid::now_v7().to_string());
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("年度回顾.PNG");
        std::fs::write(&file, b"original").unwrap();
        assert!(
            super::write_export_file(&file, "html", b"wrong")
                .await
                .is_err()
        );
        assert_eq!(std::fs::read(&file).unwrap(), b"original");
        super::write_export_file(&file, "png", b"new")
            .await
            .unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"new");
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        assert!(
            super::write_export_file(&file, "png", b"new")
                .await
                .is_err()
        );
        std::fs::remove_dir(&file).unwrap();
        // 若替换失败后留下临时文件，非递归删除会失败。
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn configured_path_allows_undefined_variable() {
        #[cfg(windows)]
        let path = r"%REINA_TEST_UNDEFINED%\Games";
        #[cfg(not(windows))]
        let path = "$REINA_TEST_UNDEFINED/Games";

        assert!(validate_configured_user_path(path).is_ok());
    }

    #[test]
    fn configured_path_rejects_relative_path() {
        assert!(validate_configured_user_path("games").is_err());
    }
}
