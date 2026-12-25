use crate::database::repository::game_stats_repository::GameStatsRepository;
use crate::database::repository::game_stats_repository::{
    GameLastPlayed, SessionSummary, StatisticsDistribution,
};
use sea_orm::DatabaseConnection;
use uuid::Uuid;

pub(crate) async fn create_manual_game_session_data(
    db: &DatabaseConnection,
    game_id: Uuid,
    start_time: i32,
    duration: i32,
) -> Result<Uuid, String> {
    GameStatsRepository::create_manual_session(db, game_id, start_time, duration)
        .await
        .map(|session| session.session_id.0)
        .map_err(|e| format!("创建游戏会话失败: {}", e))
}

pub(crate) async fn rebuild_game_statistics_data(
    db: &DatabaseConnection,
    game_id: Uuid,
) -> Result<(), String> {
    GameStatsRepository::rebuild_statistics(db, game_id)
        .await
        .map_err(|e| format!("重建游戏统计失败: {}", e))
}

pub(crate) async fn get_game_sessions_data(
    db: &DatabaseConnection,
    game_id: Uuid,
    limit: u64,
    offset: u64,
) -> Result<Vec<crate::entity::game_sessions::Model>, String> {
    GameStatsRepository::get_sessions(db, game_id, limit, offset)
        .await
        .map_err(|e| format!("获取游戏会话历史失败: {}", e))
}

pub(crate) async fn get_recent_sessions_for_all_data(
    db: &DatabaseConnection,
    game_ids: Option<Vec<Uuid>>,
    limit: u64,
    offset: u64,
) -> Result<Vec<crate::entity::game_sessions::Model>, String> {
    GameStatsRepository::get_recent_sessions_for_all(db, game_ids, limit, offset)
        .await
        .map_err(|e| format!("获取最近会话失败: {}", e))
}

pub(crate) async fn delete_game_session_data(
    db: &DatabaseConnection,
    session_id: Uuid,
) -> Result<Uuid, String> {
    GameStatsRepository::delete_session_with_statistics(db, session_id)
        .await
        .map_err(|e| format!("删除游戏会话失败: {}", e))
}

pub(crate) async fn get_game_statistics_data(
    db: &DatabaseConnection,
    game_id: Uuid,
) -> Result<Option<crate::entity::game_statistics::Model>, String> {
    GameStatsRepository::get_statistics(db, game_id)
        .await
        .map_err(|e| format!("获取游戏统计失败: {}", e))
}

pub(crate) async fn get_all_game_statistics_data(
    db: &DatabaseConnection,
) -> Result<Vec<crate::entity::game_statistics::Model>, String> {
    GameStatsRepository::get_all_statistics(db)
        .await
        .map_err(|e| format!("获取所有游戏统计失败: {}", e))
}

pub(crate) async fn get_all_game_last_played_data(
    db: &DatabaseConnection,
) -> Result<Vec<GameLastPlayed>, String> {
    GameStatsRepository::get_all_last_played(db)
        .await
        .map_err(|e| format!("获取所有游戏最近游玩时间失败: {}", e))
}

pub(crate) async fn get_statistics_distribution_data(
    db: &DatabaseConnection,
    game_ids: Option<Vec<Uuid>>,
    start_date: String,
    end_date: String,
) -> Result<StatisticsDistribution, String> {
    GameStatsRepository::get_statistics_distribution(db, game_ids, &start_date, &end_date)
        .await
        .map_err(|e| format!("获取游玩时段分布失败: {}", e))
}

#[derive(serde::Serialize)]
pub(crate) struct StatisticsSummary {
    total_playtime: i64,
    games: Vec<crate::entity::game_statistics::Model>,
}

pub(crate) async fn statistics_summary(
    db: &DatabaseConnection,
) -> Result<StatisticsSummary, String> {
    let games = get_all_game_statistics_data(db).await?;
    let total_playtime = games
        .iter()
        .map(|g| i64::from(g.total_time.unwrap_or_default()))
        .sum();
    Ok(StatisticsSummary {
        total_playtime,
        games,
    })
}

pub(crate) async fn get_session_summary_data(
    db: &DatabaseConnection,
    game_ids: Vec<Uuid>,
    start_date: String,
    end_date: String,
) -> Result<SessionSummary, String> {
    GameStatsRepository::get_session_summary(db, game_ids, &start_date, &end_date)
        .await
        .map_err(|e| format!("获取游玩会话摘要失败: {e}"))
}
