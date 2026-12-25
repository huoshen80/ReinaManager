use crate::entity::prelude::*;
use crate::entity::{game_sessions, game_statistics};
use chrono::{Datelike, Local, LocalResult, NaiveDate, NaiveTime, TimeZone, Timelike};
use sea_orm::prelude::TextUuid;
use sea_orm::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

/// 每日统计数据结构
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct DailyStats {
    date: String,
    playtime: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct StatisticsProjection {
    total_time: i32,
    session_count: i32,
    last_played: Option<i32>,
    daily_stats: Vec<DailyStats>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SessionStatisticsContribution {
    duration: i32,
    daily_stats: Vec<DailyStats>,
}

#[derive(Debug, Clone, Serialize, FromQueryResult)]
pub struct GameLastPlayed {
    pub game_id: TextUuid,
    pub last_played: Option<i32>,
}

/// 指定日期范围内的会话开始时段分布。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct StatisticsDistribution {
    pub hourly: [i64; 24],
    pub weekdays: [i64; 7],
}

#[derive(Debug, Default, Serialize)]
pub struct SessionSummary {
    pub session_count: u64,
    pub first: Option<game_sessions::Model>,
    pub longest: Option<game_sessions::Model>,
    pub latest_end: Option<game_sessions::Model>,
}

fn custom_error(message: impl Into<String>) -> DbErr {
    DbErr::Custom(message.into())
}

fn timestamp_in_timezone<Tz: TimeZone>(
    timezone: &Tz,
    timestamp: i32,
) -> Result<chrono::DateTime<Tz>, DbErr> {
    match timezone.timestamp_opt(i64::from(timestamp), 0) {
        LocalResult::Single(datetime) => Ok(datetime),
        _ => Err(custom_error(format!("无效时间戳: {timestamp}"))),
    }
}

fn local_date_from_timestamp(timestamp: i32) -> Result<String, DbErr> {
    Ok(timestamp_in_timezone(&Local, timestamp)?
        .format("%Y-%m-%d")
        .to_string())
}

fn date_range_timestamps<Tz: TimeZone>(
    timezone: &Tz,
    start_date: &str,
    end_date: &str,
) -> Result<(i32, i32), DbErr> {
    let start = NaiveDate::parse_from_str(start_date, "%Y-%m-%d")
        .map_err(|_| custom_error("开始日期格式无效，应为 YYYY-MM-DD"))?;
    let end = NaiveDate::parse_from_str(end_date, "%Y-%m-%d")
        .map_err(|_| custom_error("结束日期格式无效，应为 YYYY-MM-DD"))?;
    if start > end {
        return Err(custom_error("开始日期不能晚于结束日期"));
    }

    let end_exclusive = end
        .succ_opt()
        .ok_or_else(|| custom_error("结束日期超出支持范围"))?;
    let start_timestamp = timezone
        .from_local_datetime(&start.and_time(NaiveTime::MIN))
        .earliest()
        .ok_or_else(|| custom_error("无法解析开始日期"))?
        .timestamp();
    let end_timestamp = timezone
        .from_local_datetime(&end_exclusive.and_time(NaiveTime::MIN))
        .earliest()
        .ok_or_else(|| custom_error("无法解析结束日期"))?
        .timestamp();

    Ok((
        i32::try_from(start_timestamp).map_err(|_| custom_error("开始日期超出支持范围"))?,
        i32::try_from(end_timestamp).map_err(|_| custom_error("结束日期超出支持范围"))?,
    ))
}

fn aggregate_session_distribution<Tz: TimeZone>(
    sessions: &[game_sessions::Model],
    timezone: &Tz,
) -> Result<StatisticsDistribution, DbErr> {
    let mut distribution = StatisticsDistribution::default();

    for session in sessions {
        if session.duration <= 0 {
            continue;
        }

        let start = timestamp_in_timezone(timezone, session.start_time)?;
        let hour = usize::try_from(start.hour()).map_err(|_| custom_error("小时索引无效"))?;
        let weekday = usize::try_from(start.weekday().num_days_from_sunday())
            .map_err(|_| custom_error("星期索引无效"))?;
        let duration = i64::from(session.duration);
        distribution.hourly[hour] = distribution.hourly[hour]
            .checked_add(duration)
            .ok_or_else(|| custom_error("小时分布时长溢出"))?;
        distribution.weekdays[weekday] = distribution.weekdays[weekday]
            .checked_add(duration)
            .ok_or_else(|| custom_error("星期分布时长溢出"))?;
    }

    Ok(distribution)
}

fn aggregate_session_summary<Tz: TimeZone>(
    sessions: &[game_sessions::Model],
    timezone: &Tz,
) -> Result<SessionSummary, DbErr> {
    use std::cmp::Reverse;

    let mut count = 0;
    let mut first = None;
    let mut longest = None;
    let mut latest = None;
    let order = |s: &game_sessions::Model| (s.start_time, s.session_id.0);
    let length = |s: &game_sessions::Model| (s.duration, Reverse(order(s)));
    for session in sessions.iter().filter(|s| s.duration > 0) {
        count += 1;
        if first.is_none_or(|s| order(session) < order(s)) {
            first = Some(session);
        }
        if longest.is_none_or(|s| length(session) > length(s)) {
            longest = Some(session);
        }
        if session.end_time > session.start_time {
            let end = timestamp_in_timezone(timezone, session.end_time)?;
            // 凌晨五点前仍归入前一晚，只调整时刻的排序，不改变展示日期。
            let key = (end.hour() < 5, end.time(), Reverse(order(session)));
            if latest.is_none_or(|(previous, _)| key > previous) {
                latest = Some((key, session));
            }
        }
    }
    Ok(SessionSummary {
        session_count: count,
        first: first.cloned(),
        longest: longest.cloned(),
        latest_end: latest.map(|(_, s)| s.clone()),
    })
}

fn manual_session_end_time(
    start_time: i32,
    duration: i32,
    current_time: i32,
) -> Result<i32, DbErr> {
    if start_time <= 0 {
        return Err(custom_error("开始时间必须大于零"));
    }
    if duration <= 0 {
        return Err(custom_error("游玩时长必须大于零"));
    }

    let duration_seconds = duration
        .checked_mul(60)
        .ok_or_else(|| custom_error("游玩时长超出支持范围"))?;
    let end_time = start_time
        .checked_add(duration_seconds)
        .ok_or_else(|| custom_error("结束时间超出支持范围"))?;

    if end_time > current_time {
        return Err(custom_error("结束时间不能晚于当前时间"));
    }

    Ok(end_time)
}

fn next_midnight_timestamp<Tz: TimeZone>(
    timezone: &Tz,
    date: chrono::NaiveDate,
) -> Result<i64, DbErr> {
    let next_date = date
        .succ_opt()
        .ok_or_else(|| custom_error("计算下一日期时溢出"))?;
    let midnight = next_date.and_time(NaiveTime::MIN);

    timezone
        .from_local_datetime(&midnight)
        .earliest()
        .map(|datetime| datetime.timestamp())
        .ok_or_else(|| custom_error(format!("无法解析本地日期: {next_date}")))
}

fn round_positive_ratio(numerator: i128, denominator: i128) -> Result<i32, DbErr> {
    if numerator < 0 || denominator <= 0 {
        return Err(custom_error("取整参数必须为非负数且分母必须大于零"));
    }

    let rounded = (numerator * 2 + denominator) / (denominator * 2);
    i32::try_from(rounded).map_err(|_| custom_error("分钟数超出 i32 范围"))
}

fn session_statistics_contribution<Tz: TimeZone>(
    session: &game_sessions::Model,
    timezone: &Tz,
) -> Result<SessionStatisticsContribution, DbErr> {
    if session.start_time <= 0 || session.end_time <= session.start_time {
        return Err(custom_error("会话起止时间无效"));
    }
    if session.duration <= 0 {
        return Err(custom_error("会话时长必须大于零"));
    }

    let start = timestamp_in_timezone(timezone, session.start_time)?;
    let end = timestamp_in_timezone(timezone, session.end_time)?;
    let start_date = start.date_naive();
    let end_date = end.date_naive();

    if start_date == end_date {
        return Ok(SessionStatisticsContribution {
            duration: session.duration,
            daily_stats: vec![DailyStats {
                date: start_date.format("%Y-%m-%d").to_string(),
                playtime: session.duration,
            }],
        });
    }

    let total_seconds = i128::from(session.end_time - session.start_time);
    let mut current_date = start_date;
    let mut allocated_minutes = 0;
    let mut daily_stats = Vec::new();

    while current_date < end_date {
        let boundary = Ord::min(
            next_midnight_timestamp(timezone, current_date)?,
            i64::from(session.end_time),
        );
        let elapsed_seconds = i128::from(boundary - i64::from(session.start_time));
        let cumulative_minutes = round_positive_ratio(
            elapsed_seconds * i128::from(session.duration),
            total_seconds,
        )?;
        let day_minutes = cumulative_minutes
            .checked_sub(allocated_minutes)
            .ok_or_else(|| custom_error("每日时长分配出现负数"))?;

        if day_minutes > 0 {
            daily_stats.push(DailyStats {
                date: current_date.format("%Y-%m-%d").to_string(),
                playtime: day_minutes,
            });
        }

        allocated_minutes = cumulative_minutes;
        current_date = current_date
            .succ_opt()
            .ok_or_else(|| custom_error("计算下一日期时溢出"))?;
    }

    let final_minutes = session
        .duration
        .checked_sub(allocated_minutes)
        .ok_or_else(|| custom_error("每日时长分配总和超过会话时长"))?;
    if final_minutes > 0 {
        daily_stats.push(DailyStats {
            date: end_date.format("%Y-%m-%d").to_string(),
            playtime: final_minutes,
        });
    }

    let distributed_minutes = daily_stats.iter().try_fold(0_i32, |total, item| {
        total
            .checked_add(item.playtime)
            .ok_or_else(|| custom_error("每日时长总和溢出"))
    })?;
    if distributed_minutes != session.duration {
        return Err(custom_error("每日时长分配总和与会话时长不一致"));
    }

    Ok(SessionStatisticsContribution {
        duration: session.duration,
        daily_stats,
    })
}

fn daily_stats_map(daily_stats: &[DailyStats]) -> Result<BTreeMap<String, i32>, DbErr> {
    let mut result = BTreeMap::new();

    for item in daily_stats {
        if item.playtime < 0 {
            return Err(custom_error("每日统计不能为负数"));
        }
        if result.insert(item.date.clone(), item.playtime).is_some() {
            return Err(custom_error(format!("每日统计包含重复日期: {}", item.date)));
        }
    }

    Ok(result)
}

fn sorted_daily_stats(daily_stats: BTreeMap<String, i32>) -> Vec<DailyStats> {
    daily_stats
        .into_iter()
        .rev()
        .filter_map(|(date, playtime)| (playtime > 0).then_some(DailyStats { date, playtime }))
        .collect()
}

fn calculate_statistics<Tz: TimeZone>(
    sessions: &[game_sessions::Model],
    timezone: &Tz,
) -> Result<StatisticsProjection, DbErr> {
    let mut projection = StatisticsProjection {
        total_time: 0,
        session_count: 0,
        last_played: None,
        daily_stats: Vec::new(),
    };

    for session in sessions {
        apply_session_insert(&mut projection, session, timezone)?;
    }

    Ok(projection)
}

fn apply_session_insert<Tz: TimeZone>(
    projection: &mut StatisticsProjection,
    session: &game_sessions::Model,
    timezone: &Tz,
) -> Result<(), DbErr> {
    let contribution = session_statistics_contribution(session, timezone)?;
    let mut daily_stats = daily_stats_map(&projection.daily_stats)?;

    projection.total_time = projection
        .total_time
        .checked_add(contribution.duration)
        .ok_or_else(|| custom_error("总游玩时长溢出"))?;
    projection.session_count = projection
        .session_count
        .checked_add(1)
        .ok_or_else(|| custom_error("会话次数溢出"))?;
    projection.last_played = Some(
        projection
            .last_played
            .map_or(session.end_time, |value| Ord::max(value, session.end_time)),
    );

    for item in contribution.daily_stats {
        let playtime = daily_stats.entry(item.date).or_default();
        *playtime = playtime
            .checked_add(item.playtime)
            .ok_or_else(|| custom_error("每日游玩时长溢出"))?;
    }

    projection.daily_stats = sorted_daily_stats(daily_stats);
    Ok(())
}

fn apply_session_delete<Tz: TimeZone>(
    projection: &mut StatisticsProjection,
    session: &game_sessions::Model,
    remaining_last_played: Option<i32>,
    timezone: &Tz,
) -> Result<(), DbErr> {
    let contribution = session_statistics_contribution(session, timezone)?;
    let mut daily_stats = daily_stats_map(&projection.daily_stats)?;

    projection.total_time = projection
        .total_time
        .checked_sub(contribution.duration)
        .filter(|value| *value >= 0)
        .ok_or_else(|| custom_error("总游玩时长与会话记录不一致"))?;
    projection.session_count = projection
        .session_count
        .checked_sub(1)
        .filter(|value| *value >= 0)
        .ok_or_else(|| custom_error("会话次数与会话记录不一致"))?;

    for item in contribution.daily_stats {
        let playtime = daily_stats
            .get_mut(&item.date)
            .ok_or_else(|| custom_error(format!("每日统计缺少日期: {}", item.date)))?;
        *playtime = playtime
            .checked_sub(item.playtime)
            .filter(|value| *value >= 0)
            .ok_or_else(|| custom_error(format!("每日统计与会话记录不一致: {}", item.date)))?;
    }

    projection.last_played = if projection.session_count == 0 {
        None
    } else if projection.last_played == Some(session.end_time) {
        remaining_last_played
            .map(Some)
            .ok_or_else(|| custom_error("无法确定剩余会话的最近游玩时间"))?
    } else {
        projection.last_played
    };
    projection.daily_stats = sorted_daily_stats(daily_stats);

    Ok(())
}

fn projection_from_model(
    statistics: game_statistics::Model,
) -> Result<StatisticsProjection, DbErr> {
    let total_time = statistics
        .total_time
        .ok_or_else(|| custom_error("统计记录缺少 total_time"))?;
    let session_count = statistics
        .session_count
        .ok_or_else(|| custom_error("统计记录缺少 session_count"))?;
    let daily_stats = statistics
        .daily_stats
        .as_deref()
        .map(GameStatsRepository::parse_daily_stats)
        .transpose()
        .map_err(custom_error)?
        .unwrap_or_default();

    if total_time < 0 || session_count < 0 {
        return Err(custom_error("统计记录包含负数"));
    }
    daily_stats_map(&daily_stats)?;

    Ok(StatisticsProjection {
        total_time,
        session_count,
        last_played: statistics.last_played,
        daily_stats,
    })
}

/// 游戏统计仓库
pub struct GameStatsRepository;

impl GameStatsRepository {
    // ==================== 游戏会话操作 ====================

    async fn insert_session<C>(
        db: &C,
        game_id: Uuid,
        start_time: i32,
        end_time: i32,
        duration: i32,
        date: String,
    ) -> Result<game_sessions::Model, DbErr>
    where
        C: ConnectionTrait,
    {
        game_sessions::ActiveModel {
            session_id: Set(Uuid::now_v7().into()),
            game_id: Set(game_id.into()),
            start_time: Set(start_time),
            end_time: Set(end_time),
            duration: Set(duration),
            date: Set(date),
        }
        .insert(db)
        .await
    }

    /// 在同一事务内写入会话并增量更新统计
    pub async fn record_session_with_statistics(
        db: &DatabaseConnection,
        game_id: Uuid,
        start_time: i32,
        end_time: i32,
        duration: i32,
    ) -> Result<game_sessions::Model, DbErr> {
        let date = local_date_from_timestamp(end_time)?;
        let transaction = db.begin().await?;
        let session =
            Self::insert_session(&transaction, game_id, start_time, end_time, duration, date)
                .await?;

        let projection = match Self::get_projection(&transaction, game_id).await {
            Ok(Some(mut projection)) => {
                if apply_session_insert(&mut projection, &session, &Local).is_ok() {
                    projection
                } else {
                    Self::calculate_projection(&transaction, game_id).await?
                }
            }
            Ok(None) | Err(_) => Self::calculate_projection(&transaction, game_id).await?,
        };

        Self::upsert_projection(&transaction, game_id, projection).await?;
        transaction.commit().await?;
        Ok(session)
    }

    /// 根据开始时间和分钟数创建手动会话
    pub async fn create_manual_session(
        db: &DatabaseConnection,
        game_id: Uuid,
        start_time: i32,
        duration: i32,
    ) -> Result<game_sessions::Model, DbErr> {
        crate::entity::identity::validate(game_id).map_err(DbErr::Custom)?;

        let current_time = i32::try_from(chrono::Utc::now().timestamp())
            .map_err(|_| custom_error("当前时间超出数据库整数范围"))?;
        let end_time = manual_session_end_time(start_time, duration, current_time)?;

        Self::record_session_with_statistics(db, game_id, start_time, end_time, duration).await
    }

    /// 从事实会话重建指定游戏的统计投影
    pub async fn rebuild_statistics(db: &DatabaseConnection, game_id: Uuid) -> Result<(), DbErr> {
        crate::entity::identity::validate(game_id).map_err(DbErr::Custom)?;

        let transaction = db.begin().await?;
        let projection = Self::calculate_projection(&transaction, game_id).await?;
        Self::upsert_projection(&transaction, game_id, projection).await?;
        transaction.commit().await
    }

    /// 获取游戏会话历史
    pub async fn get_sessions(
        db: &DatabaseConnection,
        game_id: Uuid,
        limit: u64,
        offset: u64,
    ) -> Result<Vec<game_sessions::Model>, DbErr> {
        GameSessions::find()
            .filter(game_sessions::Column::GameId.eq(TextUuid(game_id)))
            .order_by_desc(game_sessions::Column::StartTime)
            .order_by_desc(game_sessions::Column::SessionId)
            .limit(limit)
            .offset(offset)
            .all(db)
            .await
    }

    /// 获取指定游戏范围内的全局最近会话
    pub async fn get_recent_sessions_for_all(
        db: &DatabaseConnection,
        game_ids: Option<Vec<Uuid>>,
        limit: u64,
        offset: u64,
    ) -> Result<Vec<game_sessions::Model>, DbErr> {
        // None 表示全库，界面显式传入空列表时仍然只查询空范围。
        let mut query = GameSessions::find();
        if let Some(ids) = game_ids {
            if ids.is_empty() {
                return Ok(Default::default());
            }
            query =
                query.filter(game_sessions::Column::GameId.is_in(ids.into_iter().map(TextUuid)));
        }
        let sessions = query
            .order_by_desc(game_sessions::Column::StartTime)
            .order_by_desc(game_sessions::Column::SessionId)
            .limit(limit)
            .offset(offset)
            .all(db)
            .await?;

        Ok(sessions)
    }

    /// 在同一事务内删除会话并增量更新统计
    pub async fn delete_session_with_statistics(
        db: &DatabaseConnection,
        session_id: Uuid,
    ) -> Result<Uuid, DbErr> {
        let transaction = db.begin().await?;
        let session = GameSessions::find_by_id(session_id)
            .one(&transaction)
            .await?
            .ok_or_else(|| DbErr::RecordNotFound(format!("会话不存在: {session_id}")))?;
        let statistics = GameStatistics::find_by_id(session.game_id.0)
            .one(&transaction)
            .await?;

        GameSessions::delete_by_id(session_id)
            .exec(&transaction)
            .await?;

        let projection = match statistics.map(projection_from_model).transpose() {
            Ok(Some(mut projection)) => {
                let remaining_last_played = if projection.last_played == Some(session.end_time) {
                    Self::get_latest_session_end(&transaction, session.game_id.0).await?
                } else {
                    projection.last_played
                };

                if apply_session_delete(&mut projection, &session, remaining_last_played, &Local)
                    .is_ok()
                {
                    projection
                } else {
                    Self::calculate_projection(&transaction, session.game_id.0).await?
                }
            }
            Ok(None) | Err(_) => {
                Self::calculate_projection(&transaction, session.game_id.0).await?
            }
        };

        Self::upsert_projection(&transaction, session.game_id.0, projection).await?;
        transaction.commit().await?;
        Ok(session.game_id.0)
    }

    // ==================== 游戏统计操作 ====================

    async fn get_projection<C>(db: &C, game_id: Uuid) -> Result<Option<StatisticsProjection>, DbErr>
    where
        C: ConnectionTrait,
    {
        GameStatistics::find_by_id(game_id)
            .one(db)
            .await?
            .map(projection_from_model)
            .transpose()
    }

    async fn calculate_projection<C>(db: &C, game_id: Uuid) -> Result<StatisticsProjection, DbErr>
    where
        C: ConnectionTrait,
    {
        let sessions = GameSessions::find()
            .filter(game_sessions::Column::GameId.eq(TextUuid(game_id)))
            .all(db)
            .await?;

        calculate_statistics(&sessions, &Local)
    }

    async fn get_latest_session_end<C>(db: &C, game_id: Uuid) -> Result<Option<i32>, DbErr>
    where
        C: ConnectionTrait,
    {
        Ok(GameSessions::find()
            .filter(game_sessions::Column::GameId.eq(TextUuid(game_id)))
            .order_by_desc(game_sessions::Column::EndTime)
            .one(db)
            .await?
            .map(|session| session.end_time))
    }

    async fn upsert_projection(
        db: &DatabaseTransaction,
        game_id: Uuid,
        projection: StatisticsProjection,
    ) -> Result<(), DbErr> {
        let daily_stats = serde_json::to_string(&projection.daily_stats)
            .map_err(|error| custom_error(format!("序列化每日统计失败: {error}")))?;

        let statistics = game_statistics::ActiveModel {
            game_id: Set(game_id.into()),
            total_time: Set(Some(projection.total_time)),
            session_count: Set(Some(projection.session_count)),
            last_played: Set(projection.last_played),
            daily_stats: Set(Some(daily_stats)),
        };

        if GameStatistics::find_by_id(game_id).one(db).await?.is_some() {
            statistics.update(db).await?;
        } else {
            statistics.insert(db).await?;
        }

        Ok(())
    }

    /// 获取游戏统计信息
    pub async fn get_statistics(
        db: &DatabaseConnection,
        game_id: Uuid,
    ) -> Result<Option<game_statistics::Model>, DbErr> {
        GameStatistics::find_by_id(game_id).one(db).await
    }

    /// 解析每日统计数据
    fn parse_daily_stats(daily_stats_json: &str) -> Result<Vec<DailyStats>, String> {
        serde_json::from_str(daily_stats_json)
            .map_err(|e| format!("Failed to parse daily_stats: {}", e))
    }

    /// 获取所有游戏统计数据
    pub async fn get_all_statistics(
        db: &DatabaseConnection,
    ) -> Result<Vec<game_statistics::Model>, DbErr> {
        GameStatistics::find().all(db).await
    }

    /// 获取所有游戏的最近游玩时间，不包含 daily_stats 大字段。
    pub async fn get_all_last_played(
        db: &DatabaseConnection,
    ) -> Result<Vec<GameLastPlayed>, DbErr> {
        GameStatistics::find()
            .select_only()
            .column(game_statistics::Column::GameId)
            .column(game_statistics::Column::LastPlayed)
            .into_model::<GameLastPlayed>()
            .all(db)
            .await
    }

    async fn sessions_in_range(
        db: &DatabaseConnection,
        game_ids: Option<Vec<Uuid>>,
        start_date: &str,
        end_date: &str,
    ) -> Result<Vec<game_sessions::Model>, DbErr> {
        for &id in game_ids.iter().flatten() {
            crate::entity::identity::validate(id).map_err(DbErr::Custom)?;
        }
        let (start_timestamp, end_timestamp) = date_range_timestamps(&Local, start_date, end_date)?;
        // None 表示全库，界面显式传入空列表时仍然只查询空范围。
        let mut query = GameSessions::find();
        if let Some(ids) = game_ids {
            if ids.is_empty() {
                return Ok(Default::default());
            }
            query =
                query.filter(game_sessions::Column::GameId.is_in(ids.into_iter().map(TextUuid)));
        }
        query
            .filter(game_sessions::Column::StartTime.gte(start_timestamp))
            .filter(game_sessions::Column::StartTime.lt(end_timestamp))
            .all(db)
            .await
    }

    pub async fn get_statistics_distribution(
        db: &DatabaseConnection,
        game_ids: Option<Vec<Uuid>>,
        start_date: &str,
        end_date: &str,
    ) -> Result<StatisticsDistribution, DbErr> {
        let sessions = Self::sessions_in_range(db, game_ids, start_date, end_date).await?;
        aggregate_session_distribution(&sessions, &Local)
    }

    pub async fn get_session_summary(
        db: &DatabaseConnection,
        game_ids: Vec<Uuid>,
        start_date: &str,
        end_date: &str,
    ) -> Result<SessionSummary, DbErr> {
        let sessions = Self::sessions_in_range(db, Some(game_ids), start_date, end_date).await?;
        aggregate_session_summary(&sessions, &Local)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use chrono::{FixedOffset, TimeZone};
    use sea_orm::{Database, Statement};

    pub(crate) fn id(n: u64) -> Uuid {
        Uuid::parse_str(&format!("01900000-0000-7000-8000-{n:012x}")).unwrap()
    }

    fn timezone() -> FixedOffset {
        FixedOffset::east_opt(8 * 60 * 60).expect("固定时区应有效")
    }

    fn timestamp(day: u32, hour: u32) -> i32 {
        timezone()
            .with_ymd_and_hms(2026, 1, day, hour, 0, 0)
            .single()
            .expect("测试日期应有效")
            .timestamp()
            .try_into()
            .expect("测试时间戳应在 i32 范围内")
    }

    fn session(
        session_id: u64,
        start_time: i32,
        end_time: i32,
        duration: i32,
    ) -> game_sessions::Model {
        game_sessions::Model {
            session_id: id(session_id).into(),
            game_id: id(1).into(),
            start_time,
            end_time,
            duration,
            date: "2026-01-01".to_string(),
        }
    }

    pub(crate) async fn test_database() -> DatabaseConnection {
        let db = Database::connect("sqlite::memory:")
            .await
            .expect("内存数据库应连接成功");
        db.execute_unprepared("PRAGMA foreign_keys = ON")
            .await
            .expect("应启用外键");
        db.execute_unprepared(
            r#"CREATE TABLE games (
                id TEXT PRIMARY KEY NOT NULL,
                id_type TEXT NOT NULL
            )"#,
        )
        .await
        .expect("应创建 games 表");
        db.execute_unprepared(
            r#"CREATE TABLE game_sessions (
                session_id TEXT PRIMARY KEY NOT NULL,
                game_id TEXT NOT NULL,
                start_time INTEGER NOT NULL,
                end_time INTEGER NOT NULL,
                duration INTEGER NOT NULL,
                date TEXT NOT NULL,
                FOREIGN KEY(game_id) REFERENCES games(id) ON DELETE CASCADE
            )"#,
        )
        .await
        .expect("应创建 game_sessions 表");
        db.execute_unprepared(
            r#"CREATE TABLE game_statistics (
                game_id TEXT PRIMARY KEY NOT NULL,
                total_time INTEGER,
                session_count INTEGER,
                last_played INTEGER,
                daily_stats TEXT,
                FOREIGN KEY(game_id) REFERENCES games(id) ON DELETE CASCADE
            )"#,
        )
        .await
        .expect("应创建 game_statistics 表");
        db.execute_raw(Statement::from_string(
            DatabaseBackend::Sqlite,
            "INSERT INTO games (id, id_type) VALUES ('01900000-0000-7000-8000-000000000001', 'custom')",
        ))
        .await
        .expect("应插入测试游戏");
        db
    }

    #[test]
    fn same_day_session_belongs_to_start_date() {
        let session = session(1, timestamp(1, 10), timestamp(1, 12), 90);

        let contribution =
            session_statistics_contribution(&session, &timezone()).expect("统计应成功");

        assert_eq!(
            contribution.daily_stats,
            vec![DailyStats {
                date: "2026-01-01".to_string(),
                playtime: 90,
            }]
        );
    }

    #[test]
    fn multi_day_distribution_preserves_total_duration() {
        let session = session(1, timestamp(1, 23), timestamp(3, 1), 120);

        let contribution =
            session_statistics_contribution(&session, &timezone()).expect("统计应成功");

        assert_eq!(
            contribution.daily_stats,
            vec![
                DailyStats {
                    date: "2026-01-01".to_string(),
                    playtime: 5,
                },
                DailyStats {
                    date: "2026-01-02".to_string(),
                    playtime: 110,
                },
                DailyStats {
                    date: "2026-01-03".to_string(),
                    playtime: 5,
                },
            ]
        );
        assert_eq!(
            contribution
                .daily_stats
                .iter()
                .map(|item| item.playtime)
                .sum::<i32>(),
            session.duration
        );
    }

    #[test]
    fn incremental_delete_matches_remaining_sessions() {
        let sessions = vec![
            session(1, timestamp(1, 10), timestamp(1, 12), 90),
            session(2, timestamp(1, 23), timestamp(3, 1), 120),
            session(3, timestamp(3, 9), timestamp(3, 10), 45),
        ];
        let mut projection = calculate_statistics(&sessions, &timezone()).expect("完整统计应成功");

        apply_session_delete(
            &mut projection,
            &sessions[2],
            Some(sessions[1].end_time),
            &timezone(),
        )
        .expect("删除统计应成功");

        let expected = calculate_statistics(&sessions[..2], &timezone()).expect("完整统计应成功");
        assert_eq!(projection, expected);
    }

    #[test]
    fn invalid_projection_is_rejected_before_deletion() {
        let target = session(1, timestamp(1, 10), timestamp(1, 12), 90);
        let mut projection = StatisticsProjection {
            total_time: 10,
            session_count: 1,
            last_played: Some(target.end_time),
            daily_stats: vec![DailyStats {
                date: "2026-01-01".to_string(),
                playtime: 10,
            }],
        };

        assert!(apply_session_delete(&mut projection, &target, None, &timezone()).is_err());
    }

    #[test]
    fn manual_session_rejects_future_end_time_and_overflow() {
        assert!(manual_session_end_time(1_700_000_000, 90, 1_700_000_100).is_err());
        assert!(manual_session_end_time(i32::MAX - 30, 1, i32::MAX).is_err());
    }

    #[test]
    fn latest_end_compares_local_nights_independently_of_session_length() {
        let sessions = [
            session(1, timestamp(1, 16), timestamp(1, 23), 420),
            session(2, timestamp(2, 23), timestamp(3, 2), 180),
            session(3, timestamp(4, 4), timestamp(4, 5), 60),
            session(4, timestamp(5, 3), timestamp(5, 4), 0),
            session(5, timestamp(6, 4), timestamp(6, 3), 60),
        ];
        let stats = aggregate_session_summary(&sessions, &timezone()).unwrap();
        assert_eq!(stats.session_count, 4);
        assert_eq!(stats.first.as_ref(), Some(&sessions[0]));
        assert_eq!(stats.latest_end.as_ref(), Some(&sessions[1]));
        assert_eq!(stats.longest.as_ref(), Some(&sessions[0]));
    }

    #[test]
    fn summary_breaks_ties_by_start_time_then_id() {
        let sessions = [
            session(1, timestamp(2, 20), timestamp(2, 22), 120),
            session(3, timestamp(1, 20), timestamp(1, 22), 120),
            session(2, timestamp(1, 20), timestamp(1, 22), 120),
        ];
        let stats = aggregate_session_summary(&sessions, &timezone()).unwrap();
        for record in [stats.first, stats.longest, stats.latest_end] {
            assert_eq!(record.as_ref(), Some(&sessions[2]));
        }
    }

    #[test]
    fn session_distribution_uses_local_start_hour_and_weekday() {
        let sessions = vec![
            session(1, timestamp(1, 9), timestamp(1, 11), 90),
            session(2, timestamp(1, 9), timestamp(1, 10), 30),
            session(3, timestamp(2, 20), timestamp(2, 21), 45),
        ];

        let distribution =
            aggregate_session_distribution(&sessions, &timezone()).expect("时段统计应成功");

        assert_eq!(distribution.hourly[9], 120);
        assert_eq!(
            serde_json::to_value(&distribution).unwrap(),
            serde_json::json!({
                "hourly": distribution.hourly,
                "weekdays": distribution.weekdays
            })
        );
        assert_eq!(distribution.hourly[20], 45);
        assert_eq!(distribution.weekdays[4], 120);
        assert_eq!(distribution.weekdays[5], 45);
        assert_eq!(distribution.hourly.iter().sum::<i64>(), 165);
        assert_eq!(distribution.weekdays.iter().sum::<i64>(), 165);
    }

    #[test]
    fn session_distribution_skips_non_positive_durations() {
        let sessions = vec![
            session(1, timestamp(1, 9), timestamp(1, 10), 30),
            session(2, timestamp(1, 10), timestamp(1, 11), 0),
            session(3, timestamp(1, 11), timestamp(1, 12), -15),
        ];

        let distribution =
            aggregate_session_distribution(&sessions, &timezone()).expect("脏数据不应中断统计");

        assert_eq!(distribution.hourly[9], 30);
        assert_eq!(distribution.hourly.iter().sum::<i64>(), 30);
        assert_eq!(distribution.weekdays.iter().sum::<i64>(), 30);
    }

    #[test]
    fn date_range_validation_is_inclusive_and_rejects_reverse_order() {
        let (start, end) =
            date_range_timestamps(&timezone(), "2026-01-01", "2026-01-02").expect("日期范围应有效");

        assert_eq!(start, timestamp(1, 0));
        assert_eq!(end, timestamp(3, 0));
        assert!(date_range_timestamps(&timezone(), "2026-01-03", "2026-01-02").is_err());
        assert!(date_range_timestamps(&timezone(), "2026/01/01", "2026-01-02").is_err());
    }

    #[tokio::test]
    async fn session_summary_respects_visible_games_and_local_day_boundaries() {
        let db = test_database().await;
        let day = "2026-01-02";
        let (start, end) = date_range_timestamps(&Local, day, day).unwrap();
        for at in [start - 60, start, end] {
            GameStatsRepository::record_session_with_statistics(&db, id(1), at, at + 60, 1)
                .await
                .unwrap();
        }
        for ids in [vec![], vec![id(2)]] {
            let summary = GameStatsRepository::get_session_summary(&db, ids, day, day)
                .await
                .unwrap();
            assert_eq!(summary.session_count, 0);
            assert!(summary.first.is_none());
        }
        let summary = GameStatsRepository::get_session_summary(&db, vec![id(1)], day, day)
            .await
            .unwrap();
        assert_eq!(summary.session_count, 1);
        assert_eq!(summary.first.unwrap().start_time, start);
    }

    #[tokio::test]
    async fn equal_start_times_page_by_descending_session_id() {
        let db = test_database().await;
        for _ in 0..2 {
            GameStatsRepository::record_session_with_statistics(
                &db,
                id(1),
                timestamp(1, 10),
                timestamp(1, 11),
                60,
            )
            .await
            .unwrap();
        }
        let first = GameStatsRepository::get_sessions(&db, id(1), 1, 0)
            .await
            .unwrap();
        let second = GameStatsRepository::get_recent_sessions_for_all(&db, None, 1, 1)
            .await
            .unwrap();
        assert!(first[0].session_id.0 > second[0].session_id.0);
    }

    #[tokio::test]
    async fn session_insert_and_delete_update_statistics_atomically() {
        let db = test_database().await;
        let start_time = timestamp(1, 10);
        let end_time = timestamp(1, 12);

        let inserted = GameStatsRepository::record_session_with_statistics(
            &db,
            id(1),
            start_time,
            end_time,
            90,
        )
        .await
        .expect("会话和统计应同时写入");
        let statistics = GameStatistics::find_by_id(id(1))
            .one(&db)
            .await
            .expect("统计查询应成功")
            .expect("统计记录应存在");

        assert_eq!(statistics.total_time, Some(90));
        assert_eq!(statistics.session_count, Some(1));
        assert_eq!(statistics.last_played, Some(end_time));

        GameStatsRepository::delete_session_with_statistics(&db, inserted.session_id.0)
            .await
            .expect("会话和统计应同时更新");
        let statistics = GameStatistics::find_by_id(id(1))
            .one(&db)
            .await
            .expect("统计查询应成功")
            .expect("统计记录应保留");

        assert_eq!(statistics.total_time, Some(0));
        assert_eq!(statistics.session_count, Some(0));
        assert_eq!(statistics.last_played, None);
        assert_eq!(statistics.daily_stats.as_deref(), Some("[]"));
    }

    #[tokio::test]
    async fn statistics_failure_rolls_back_session_insert() {
        let db = test_database().await;
        db.execute_unprepared(
            r#"CREATE TRIGGER reject_statistics_insert
               BEFORE INSERT ON game_statistics
               BEGIN
                   SELECT RAISE(FAIL, 'forced statistics failure');
               END"#,
        )
        .await
        .expect("应创建失败触发器");

        let result = GameStatsRepository::record_session_with_statistics(
            &db,
            id(1),
            timestamp(1, 10),
            timestamp(1, 12),
            90,
        )
        .await;

        assert!(result.is_err());
        assert_eq!(
            GameSessions::find()
                .count(&db)
                .await
                .expect("会话计数应成功"),
            0
        );
    }

    #[tokio::test]
    async fn rebuild_statistics_repairs_existing_projection() {
        let db = test_database().await;
        let end_time = timestamp(1, 12);
        GameStatsRepository::record_session_with_statistics(
            &db,
            id(1),
            timestamp(1, 10),
            end_time,
            90,
        )
        .await
        .expect("会话写入应成功");
        db.execute_raw(Statement::from_string(
            DatabaseBackend::Sqlite,
            "UPDATE game_statistics SET total_time = 1, session_count = 99",
        ))
        .await
        .expect("应写入错误投影");

        GameStatsRepository::rebuild_statistics(&db, id(1))
            .await
            .expect("单游戏统计应重建成功");
        let statistics = GameStatistics::find_by_id(id(1))
            .one(&db)
            .await
            .expect("统计查询应成功")
            .expect("统计记录应存在");

        assert_eq!(statistics.total_time, Some(90));
        assert_eq!(statistics.session_count, Some(1));
        assert_eq!(statistics.last_played, Some(end_time));
    }
}
