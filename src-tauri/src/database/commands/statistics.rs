use crate::database::repository::game_stats_repository::{
    GameLastPlayed, SessionSummary, StatisticsDistribution,
};
use crate::database::service;
use sea_orm::DatabaseConnection;
use tauri::State;

/// 手动创建游戏会话
#[tauri::command]
pub async fn create_manual_game_session(
    db: State<'_, DatabaseConnection>,
    game_id: i32,
    start_time: i32,
    duration: i32,
) -> Result<i32, String> {
    service::create_manual_game_session_data(&db, game_id, start_time, duration).await
}

/// 修复/调试命令：从全部事实会话重建指定游戏的统计投影
///
/// 常规会话增删已在事务内同步维护统计，不应调用此命令。
#[tauri::command]
pub async fn rebuild_game_statistics(
    db: State<'_, DatabaseConnection>,
    game_id: i32,
) -> Result<(), String> {
    service::rebuild_game_statistics_data(&db, game_id).await
}

/// 获取游戏会话历史
#[tauri::command]
pub async fn get_game_sessions(
    db: State<'_, DatabaseConnection>,
    game_id: i32,
    limit: u64,
    offset: u64,
) -> Result<Vec<crate::entity::game_sessions::Model>, String> {
    service::get_game_sessions_data(&db, game_id, limit, offset).await
}

/// 获取指定游戏范围内的全局最近会话
#[tauri::command]
pub async fn get_recent_sessions_for_all(
    db: State<'_, DatabaseConnection>,
    game_ids: Vec<i32>,
    limit: u64,
    offset: u64,
) -> Result<Vec<crate::entity::game_sessions::Model>, String> {
    service::get_recent_sessions_for_all_data(&db, Some(game_ids), limit, offset).await
}

/// 删除游戏会话
#[tauri::command]
pub async fn delete_game_session(
    db: State<'_, DatabaseConnection>,
    session_id: i32,
) -> Result<i32, String> {
    service::delete_game_session_data(&db, session_id).await
}

/// 获取游戏统计信息
#[tauri::command]
pub async fn get_game_statistics(
    db: State<'_, DatabaseConnection>,
    game_id: i32,
) -> Result<Option<crate::entity::game_statistics::Model>, String> {
    service::get_game_statistics_data(&db, game_id).await
}

/// 获取所有游戏统计信息
#[tauri::command]
pub async fn get_all_game_statistics(
    db: State<'_, DatabaseConnection>,
) -> Result<Vec<crate::entity::game_statistics::Model>, String> {
    service::get_all_game_statistics_data(&db).await
}

/// 获取所有游戏的最近游玩时间
#[tauri::command]
pub async fn get_all_game_last_played(
    db: State<'_, DatabaseConnection>,
) -> Result<Vec<GameLastPlayed>, String> {
    service::get_all_game_last_played_data(&db).await
}

/// 获取指定游戏和日期范围内的游玩时段分布
#[tauri::command]
pub async fn get_statistics_distribution(
    db: State<'_, DatabaseConnection>,
    game_ids: Vec<i32>,
    start_date: String,
    end_date: String,
) -> Result<StatisticsDistribution, String> {
    service::get_statistics_distribution_data(&db, Some(game_ids), start_date, end_date).await
}

#[tauri::command]
pub async fn get_session_summary(
    db: State<'_, DatabaseConnection>,
    game_ids: Vec<i32>,
    start_date: String,
    end_date: String,
) -> Result<SessionSummary, String> {
    service::get_session_summary_data(&db, game_ids, start_date, end_date).await
}
