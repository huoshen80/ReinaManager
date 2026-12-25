use super::{
    persistence::{
        fail_task, find_active_task_by_dedupe, find_task, remove_download_artifacts,
        remove_task_artifacts, set_task_cancelled,
    },
    runner::spawn_task,
    types::{
        ACTIVE_TASK_STATUSES, GAME_INSTALL_TASK_TYPE, GameInstallTaskPayloadV1, TaskFailure,
        TaskRuntimeState, wait_for_task_completion,
    },
    workflow::{
        emit_game_install_failed, game_install_dedupe_key, import_installed_game,
        parse_game_install_payload, parse_game_install_result,
    },
};
use crate::database::dto::InsertGameData;
use crate::entity::tasks;
use crate::install::protocol::InstallRequest;
use crate::utils::fs::normalize_install_root_path;
use sea_orm::*;
use std::path::Path;
use tauri::{Manager, State};

#[tauri::command]
pub async fn create_game_install_task(
    app: tauri::AppHandle,
    db: State<'_, DatabaseConnection>,
    request: InstallRequest,
    install_root: String,
) -> Result<tasks::Model, String> {
    let _database_guard = lock_task().await?;
    let request = request.validate()?;
    let configured_install_root = install_root.trim().to_string();
    let install_root = normalize_install_root_path(&configured_install_root)?;
    let payload =
        GameInstallTaskPayloadV1::new(request.clone(), configured_install_root, &install_root);

    let dedupe_key = game_install_dedupe_key(&request);
    if find_active_task_by_dedupe(db.inner(), &dedupe_key)
        .await?
        .is_some()
    {
        return Err("该资源已有进行中的安装任务".to_string());
    }

    let now = chrono::Utc::now().timestamp();
    let task = tasks::ActiveModel {
        id: NotSet,
        task_type: Set(GAME_INSTALL_TASK_TYPE.to_string()),
        title: Set(request.title.clone()),
        status: Set("pending".to_string()),
        stage: Set(None),
        payload_json: Set(serde_json::to_value(&payload)
            .map_err(|error| format!("序列化安装请求失败: {error}"))?),
        result_json: Set(None),
        progress_current: Set(0),
        progress_total: Set(Some(request.size as i64)),
        progress_unit: Set(Some("bytes".to_string())),
        dedupe_key: Set(Some(dedupe_key)),
        error_code: Set(None),
        error_message: Set(None),
        created_at: Set(now),
        started_at: Set(None),
        updated_at: Set(now),
        finished_at: Set(None),
    }
    .insert(db.inner())
    .await
    .map_err(|error| format!("创建安装任务失败: {error}"))?;

    spawn_task(app, db.inner().clone(), task.id)?;
    Ok(task)
}

#[tauri::command]
pub async fn list_tasks(db: State<'_, DatabaseConnection>) -> Result<Vec<tasks::Model>, String> {
    tasks::Entity::find()
        .order_by_desc(tasks::Column::CreatedAt)
        .all(db.inner())
        .await
        .map_err(|error| format!("读取任务失败: {error}"))
}

fn detached(task: &tasks::Model) -> bool {
    matches!(
        task.error_code.as_deref(),
        Some("legacy_task_detached" | "unsupported_legacy_task")
    )
}

async fn lock_task() -> Result<tokio::sync::MutexGuard<'static, ()>, String> {
    let guard = crate::backup::common::acquire_database_backup_operation_lock().await;
    crate::backup::common::ensure_database_backup_available()?;
    Ok(guard)
}

#[tauri::command]
pub async fn retry_task(
    app: tauri::AppHandle,
    db: State<'_, DatabaseConnection>,
    task_id: i64,
    payload: Option<InstallRequest>,
    archive_password: Option<String>,
) -> Result<tasks::Model, String> {
    let _database_guard = lock_task().await?;
    let mut task = find_task(db.inner(), task_id).await?;
    if task.task_type != GAME_INSTALL_TASK_TYPE {
        return Err("当前任务类型尚不支持重试".to_string());
    }
    if !matches!(task.status.as_str(), "failed" | "cancelled") {
        return Err("只有失败或已取消的任务可以重试".to_string());
    }

    if let Some(completion) = app.state::<TaskRuntimeState>().completion(task_id) {
        wait_for_task_completion(completion).await;
        task = find_task(db.inner(), task_id).await?;
        if !matches!(task.status.as_str(), "failed" | "cancelled") {
            return Err("只有失败或已取消的任务可以重试".to_string());
        }
    }

    if detached(&task) {
        return Err("无法确认旧任务文件归属，请重新创建安装任务".into());
    }
    let stored_payload = parse_game_install_payload(&task).map_err(|failure| failure.message)?;
    let mut request = match payload {
        Some(request) => request,
        None => stored_payload.request.clone(),
    };
    if let Some(archive_password) = archive_password {
        request.archive_password = Some(archive_password);
    }
    let request = request.validate()?;
    let dedupe_key = game_install_dedupe_key(&request);
    if tasks::Entity::find()
        .filter(tasks::Column::Id.ne(task_id))
        .filter(tasks::Column::DedupeKey.eq(&dedupe_key))
        .filter(tasks::Column::Status.is_in(ACTIVE_TASK_STATUSES.iter().copied()))
        .one(db.inner())
        .await
        .map_err(|error| format!("检查重复任务失败: {error}"))?
        .is_some()
    {
        return Err("该资源已有进行中的安装任务".to_string());
    }

    let has_installed_files = parse_game_install_result(&task)
        .ok()
        .flatten()
        .is_some_and(|result| Path::new(&result.install_path).is_dir());
    // checksum/size 不符说明已下载的数据本身有问题，必须清掉重来；
    // url_expired 不在其列——数据没问题，换新直链后可以从断点续传。
    let reset_partial_download = matches!(
        task.error_code.as_deref(),
        Some("checksum_mismatch" | "size_mismatch")
    );
    if reset_partial_download {
        let partial_path = stored_payload
            .download_path(task_id)
            .map_err(|failure| failure.message)?;
        remove_download_artifacts(&partial_path)
            .await
            .map_err(|failure| failure.message)?;
    }
    let updated_payload = GameInstallTaskPayloadV1 {
        request: request.clone(),
        install_root: stored_payload.install_root.clone(),
        configured_install_root: stored_payload.configured_install_root.clone(),
    };
    let payload_json = serde_json::to_value(&updated_payload)
        .map_err(|error| format!("序列化安装请求失败: {error}"))?;
    let mut active: tasks::ActiveModel = task.into();
    active.title = Set(request.title.clone());
    active.payload_json = Set(payload_json);
    active.status = Set("pending".to_string());
    active.stage = Set(None);
    if !has_installed_files {
        active.result_json = Set(None);
        if reset_partial_download {
            active.progress_current = Set(0);
        }
    }
    active.progress_total = Set(Some(request.size as i64));
    active.progress_unit = Set(Some("bytes".to_string()));
    active.dedupe_key = Set(Some(dedupe_key));
    active.error_code = Set(None);
    active.error_message = Set(None);
    active.started_at = Set(None);
    active.updated_at = Set(chrono::Utc::now().timestamp());
    active.finished_at = Set(None);
    let task = match active.update(db.inner()).await {
        Ok(task) => task,
        Err(error) => return Err(format!("重置任务失败: {error}")),
    };

    spawn_task(app, db.inner().clone(), task.id)?;
    Ok(task)
}

#[tauri::command]
pub async fn pause_task(
    app: tauri::AppHandle,
    db: State<'_, DatabaseConnection>,
    task_id: i64,
) -> Result<tasks::Model, String> {
    let _database_guard = lock_task().await?;
    let task = find_task(db.inner(), task_id).await?;
    if task.status == "paused" {
        return Ok(task);
    }
    if task.task_type != GAME_INSTALL_TASK_TYPE
        || task.status != "running"
        || task.stage.as_deref() != Some("downloading")
    {
        return Err("只有正在下载的任务可以暂停".to_string());
    }

    let completion = app
        .state::<TaskRuntimeState>()
        .pause(task_id)
        .ok_or_else(|| "下载任务当前不在运行".to_string())?;
    wait_for_task_completion(completion).await;

    let task = find_task(db.inner(), task_id).await?;
    if task.status == "paused"
        || matches!(task.status.as_str(), "completed" | "failed" | "cancelled")
    {
        Ok(task)
    } else {
        Err("下载任务未能进入暂停状态".to_string())
    }
}

#[tauri::command]
pub async fn resume_task(
    app: tauri::AppHandle,
    db: State<'_, DatabaseConnection>,
    task_id: i64,
) -> Result<tasks::Model, String> {
    let _database_guard = lock_task().await?;
    let task = find_task(db.inner(), task_id).await?;
    if task.task_type != GAME_INSTALL_TASK_TYPE
        || task.status != "paused"
        || task.stage.as_deref() != Some("downloading")
    {
        return Err("只有已暂停的下载任务可以继续".to_string());
    }

    let mut active: tasks::ActiveModel = task.into();
    active.status = Set("pending".to_string());
    active.error_code = Set(None);
    active.error_message = Set(None);
    active.updated_at = Set(chrono::Utc::now().timestamp());
    active.finished_at = Set(None);
    let task = active
        .update(db.inner())
        .await
        .map_err(|error| format!("恢复下载任务失败: {error}"))?;

    spawn_task(app, db.inner().clone(), task.id)?;
    Ok(task)
}

#[tauri::command]
pub async fn cancel_task(
    app: tauri::AppHandle,
    db: State<'_, DatabaseConnection>,
    task_id: i64,
) -> Result<tasks::Model, String> {
    let _database_guard = lock_task().await?;
    let task = find_task(db.inner(), task_id).await?;
    if matches!(task.status.as_str(), "completed" | "failed" | "cancelled") {
        return Ok(task);
    }

    if let Some(completion) = app.state::<TaskRuntimeState>().cancel(task_id) {
        wait_for_task_completion(completion).await;
    }

    let task = find_task(db.inner(), task_id).await?;
    if matches!(task.status.as_str(), "completed" | "failed" | "cancelled") {
        return Ok(task);
    }
    set_task_cancelled(db.inner(), task_id)
        .await
        .map_err(|failure| failure.message)
}

#[tauri::command]
pub async fn delete_task(
    app: tauri::AppHandle,
    db: State<'_, DatabaseConnection>,
    task_id: i64,
) -> Result<(), String> {
    let _database_guard = lock_task().await?;
    let mut task = find_task(db.inner(), task_id).await?;
    if !matches!(task.status.as_str(), "failed" | "completed" | "cancelled") {
        return Err("只有失败、已完成或已取消的任务可以删除".to_string());
    }

    if let Some(completion) = app.state::<TaskRuntimeState>().completion(task_id) {
        wait_for_task_completion(completion).await;
        task = find_task(db.inner(), task_id).await?;
        if !matches!(task.status.as_str(), "failed" | "completed" | "cancelled") {
            return Err("任务状态已变化，当前不能删除".to_string());
        }
    }

    // 导入的任务编号可能与本机旧文件重名，只允许清除任务记录。
    if !detached(&task) {
        let payload = parse_game_install_payload(&task).map_err(|failure| failure.message)?;
        let installed = parse_game_install_result(&task).map_err(|failure| failure.message)?;
        remove_task_artifacts(
            &payload,
            task_id,
            installed
                .as_ref()
                .map(|result| Path::new(&result.install_path)),
        )
        .await
        .map_err(|failure| failure.message)?;
    }
    tasks::Entity::delete_by_id(task_id)
        .exec(db.inner())
        .await
        .map_err(|error| format!("删除任务失败: {error}"))?;
    Ok(())
}

#[tauri::command]
pub async fn complete_game_install_task(
    app: tauri::AppHandle,
    db: State<'_, DatabaseConnection>,
    task_id: i64,
    metadata: InsertGameData,
) -> Result<tasks::Model, String> {
    let _database_guard = lock_task().await?;
    match import_installed_game(&app, db.inner(), task_id, metadata).await {
        Ok(task) => Ok(task),
        Err(failure) => {
            if failure.code != "invalid_task_state"
                && let Ok(task) = find_task(db.inner(), task_id).await
                && task.status == "running"
                && matches!(
                    task.stage.as_deref(),
                    Some("matching_metadata" | "importing_game")
                )
            {
                let failed =
                    fail_task(db.inner(), task_id, &failure.code, &failure.message, None).await;
                emit_game_install_failed(&app, task_id, failed.as_ref().ok(), &failure);
            }
            Err(failure.message)
        }
    }
}

#[tauri::command]
pub async fn fail_game_install_metadata(
    app: tauri::AppHandle,
    db: State<'_, DatabaseConnection>,
    task_id: i64,
    error_message: String,
) -> Result<tasks::Model, String> {
    let _database_guard = lock_task().await?;
    let task = find_task(db.inner(), task_id).await?;
    if matches!(task.status.as_str(), "completed" | "failed" | "cancelled") {
        return Ok(task);
    }
    if task.task_type != GAME_INSTALL_TASK_TYPE
        || task.stage.as_deref() != Some("matching_metadata")
    {
        return Err("安装任务当前不在元数据导入阶段".to_string());
    }

    let failure = TaskFailure::new("metadata_fetch_failed", error_message);
    let task = fail_task(db.inner(), task_id, &failure.code, &failure.message, None)
        .await
        .map_err(|failure| failure.message)?;
    emit_game_install_failed(&app, task_id, Some(&task), &failure);
    Ok(task)
}
