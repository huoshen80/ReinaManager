//! 游戏监控模块
//!
//! 使用事件驱动架构监控游戏进程的运行状态，追踪游戏时间。
//! 包含前台窗口检测、进程切换处理、逃逸进程检测等功能。

use super::{MonitoredSession, TimeTrackingMode, finalize_monitored_session};
use sea_orm::DatabaseConnection;

// ============================================================================
// 外部依赖导入
// ============================================================================
use log::{debug, error, info};
use serde_json::json;

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::SystemTime;
use std::time::{Duration, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Runtime};
use tokio::time::{Instant, MissedTickBehavior, interval};

use {
    log::warn, parking_lot::RwLock, std::collections::HashSet, std::path::Path, std::sync::OnceLock,
};

use windows::Win32::{
    Foundation::CloseHandle,
    System::{
        Diagnostics::ToolHelp::{
            CREATE_TOOLHELP_SNAPSHOT_FLAGS, CreateToolhelp32Snapshot, PROCESSENTRY32W,
            Process32FirstW, Process32NextW,
        },
        Threading::{
            GetExitCodeProcess, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
            PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess,
        },
    },
    UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
};

// ============================================================================
// 常量定义
// ============================================================================

/// 连续失败次数阈值，超过此值认为进程已结束
const MAX_CONSECUTIVE_FAILURES: u32 = 3;

/// 时间更新事件发送间隔（秒）
const TIME_UPDATE_INTERVAL_SECS: u64 = 1;

/// 监控循环检查间隔（秒）
const MONITOR_CHECK_INTERVAL_SECS: u64 = 1;

/// 等待游戏正式获得前台窗口的最长时间（秒）
const FOREGROUND_WAIT_TIMEOUT_SECS: u64 = 60;

/// 游戏尚未确认启动时，允许游戏目录连续无活动进程的最长时间（秒）
const EMPTY_PROCESS_TIMEOUT_SECS: u64 = 60;

/// 等待监控会话注册的最长时间（秒）
const SESSION_REGISTRATION_TIMEOUT_SECS: u64 = 10;

/// 未知前台进程的路径查询失败后，最多额外重试的次数。
const MAX_FOREGROUND_PATH_QUERY_RETRIES: u32 = 2;

/// 前台进程路径查询失败后的重试间隔（秒）。
const FOREGROUND_PATH_QUERY_RETRY_INTERVAL_SECS: u64 = 1;

// ============================================================================
// 数据结构定义
// ============================================================================

/// 仅缓存当前前台 PID 的查询状态，避免持续查询无关或无法访问的进程。
#[derive(Default)]
struct ForegroundProcessCache {
    last_pid: Option<u32>,
    path_query_failures: u32,
    last_path_query_at: Option<Instant>,
}

/// 活跃的监控会话信息
pub struct ActiveSession {
    /// 停止信号，用于通知监控线程停止
    pub stop_signal: Arc<AtomicBool>,
    /// 候选进程 PID 列表
    pub candidate_pids: Arc<RwLock<HashSet<u32>>>,
    /// 与前台 Hook 共享的监控状态
    monitor_state: Arc<RwLock<MonitorState>>,
}

/// 监控状态（线程安全的共享状态）
///
/// 用于在 Hook 线程和主监控循环之间共享信息
/// 使用 parking_lot::RwLock 替代 std::sync::Mutex 以避免死锁

#[derive(Debug)]
struct MonitorState {
    /// 当前是否有游戏窗口在前台
    is_foreground: bool,
    /// 当前活跃的游戏进程 PID
    best_pid: u32,
    /// 游戏是否曾经获得过前台窗口
    has_started: bool,
}

impl MonitorState {
    /// 创建新的监控状态实例
    fn new(initial_pid: u32) -> Self {
        Self {
            is_foreground: false,
            best_pid: initial_pid,
            has_started: false,
        }
    }

    fn mark_started(&mut self) {
        if self.has_started {
            return;
        }

        self.has_started = true;
        info!("检测到游戏前台窗口，确认游戏正式启动");
    }
}

/// Hook 线程守卫，确保线程在任何退出情况下都能正确停止
///
/// 使用 RAII 模式，在析构时自动发送停止信号
struct HookGuard {
    stop_signal: Arc<AtomicBool>,
}

impl HookGuard {
    fn new(stop_signal: Arc<AtomicBool>) -> Self {
        Self { stop_signal }
    }
}

impl Drop for HookGuard {
    fn drop(&mut self) {
        // 无论函数如何退出（正常返回、?, panic 等），都会触发停止信号
        self.stop_signal.store(true, Ordering::Release);
        debug!("HookGuard 析构：已发送停止信号");
    }
}

// ============================================================================
// 全局会话管理
// ============================================================================

/// 全局会话存储（使用 parking_lot::RwLock 保护 HashMap）
static ACTIVE_SESSIONS: OnceLock<RwLock<std::collections::HashMap<u32, ActiveSession>>> =
    OnceLock::new();

/// 获取全局会话存储的引用
fn get_sessions() -> &'static RwLock<std::collections::HashMap<u32, ActiveSession>> {
    ACTIVE_SESSIONS.get_or_init(|| RwLock::new(std::collections::HashMap::new()))
}
/// 注册新的监控会话
fn register_session(game_id: u32, session: ActiveSession) {
    get_sessions().write().insert(game_id, session);
}

/// 移除监控会话
fn unregister_session(game_id: u32) {
    get_sessions().write().remove(&game_id);
}

// ============================================================================
// 公共 API
// ============================================================================

/// 停止指定游戏的监控并终止所有相关进程
///
/// # Arguments
/// * `game_id` - 游戏 ID
///
/// # Returns
/// 成功返回终止的进程数量，失败返回错误信息
pub async fn stop_game_session(game_id: u32) -> Result<u32, String> {
    // CLI 可能在监控任务首次调度前请求停止，不能将尚未注册的会话误报为已停止。
    if super::is_running(game_id) && !get_sessions().read().contains_key(&game_id) {
        return Err("游戏监控正在初始化，请稍后再试".into());
    }
    // 获取会话信息
    let sessions = get_sessions().read();
    let Some(session) = sessions.get(&game_id) else {
        info!("游戏 {} 当前没有监控会话，视为已经停止", game_id);
        return Ok(0);
    };

    // 发送停止信号
    session.stop_signal.store(true, Ordering::Release);

    // 复制候选 PID 列表
    let pids: Vec<u32> = session.candidate_pids.read().iter().copied().collect();

    // 释放读锁
    drop(sessions);

    // 终止所有候选进程
    let mut terminated_count = 0u32;
    for pid in pids {
        if is_process_running(pid) {
            match terminate_process(pid) {
                Ok(_) => {
                    info!("成功终止进程 PID: {}", pid);
                    terminated_count += 1;
                }
                Err(e) => {
                    warn!("终止进程 {} 失败: {}", pid, e);
                }
            }
        }
    }

    info!(
        "游戏 {} 停止监控成功，实际终止 {} 个进程",
        game_id, terminated_count
    );
    Ok(terminated_count)
}

/// 等待游戏确认启动并处于前台，供 Magpie 安全触发放大。
///
/// 最多等待 10 秒注册会话；会话出现后继续等待游戏启动超时时间。
/// 会话停止或在观察到之后消失时提前返回。
pub async fn wait_for_game_foreground(game_id: u32) -> bool {
    let registration_started_at = Instant::now();
    let mut foreground_wait_started_at = None;
    let mut has_seen_session = false;

    loop {
        let session = get_sessions()
            .read()
            .get(&game_id)
            .map(|session| (session.stop_signal.clone(), session.monitor_state.clone()));

        if let Some((stop_signal, monitor_state)) = session {
            has_seen_session = true;
            foreground_wait_started_at.get_or_insert_with(Instant::now);
            if stop_signal.load(Ordering::Acquire) {
                debug!("游戏 {} 的监控会话已停止，取消Magpie放大", game_id);
                return false;
            }

            let (has_started, is_foreground, best_pid) = {
                let state = monitor_state.read();
                (state.has_started, state.is_foreground, state.best_pid)
            };
            if has_started && is_foreground && is_process_running(best_pid) {
                return true;
            }
        } else if has_seen_session {
            debug!("游戏 {} 的监控会话已结束，取消Magpie放大", game_id);
            return false;
        } else if registration_started_at.elapsed()
            >= Duration::from_secs(SESSION_REGISTRATION_TIMEOUT_SECS)
        {
            debug!(
                "等待游戏 {} 监控会话注册超过 {} 秒，取消Magpie放大",
                game_id, SESSION_REGISTRATION_TIMEOUT_SECS
            );
            return false;
        }

        if foreground_wait_started_at.is_some_and(|started_at: Instant| {
            started_at.elapsed() >= Duration::from_secs(FOREGROUND_WAIT_TIMEOUT_SECS)
        }) {
            debug!(
                "等待游戏 {} 前台窗口超过 {} 秒，取消Magpie放大",
                game_id, FOREGROUND_WAIT_TIMEOUT_SECS
            );
            return false;
        }

        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// 判断游戏当前是否仍可安全接收 Magpie 放大快捷键。
pub fn is_game_foreground(game_id: u32) -> bool {
    let Some(monitor_state) = get_sessions()
        .read()
        .get(&game_id)
        .filter(|session| !session.stop_signal.load(Ordering::Acquire))
        .map(|session| session.monitor_state.clone())
    else {
        return false;
    };

    let (has_started, is_foreground, best_pid) = {
        let state = monitor_state.read();
        (state.has_started, state.is_foreground, state.best_pid)
    };
    has_started && is_foreground && is_process_running(best_pid)
}

/// 启动指定游戏进程的监控
///
/// 这是模块的主入口函数，由外部调用以开始监控一个游戏进程。
///
/// # Arguments
/// * `app_handle` - Tauri 应用句柄，用于发送事件到前端
/// * `game_id` - 游戏的唯一标识符
/// * `process_id` - 要开始监控的游戏进程的初始 PID
/// * `detection_dir` - 游戏检测目录，用于在进程重启或切换后重新查找
///
/// # 工作流程
/// 1. 创建 System 实例用于进程查询
/// 2. 在异步任务中启动实际的监控循环
/// 3. 监控循环会持续运行直到游戏进程结束
pub async fn monitor_game<R: Runtime>(
    app_handle: AppHandle<R>,
    db: DatabaseConnection,
    time_tracking_mode: TimeTrackingMode,
    game_id: u32,
    process_id: u32,
    detection_dir: String,
) {
    let app_handle_clone = app_handle.clone();

    tauri::async_runtime::spawn(async move {
        if let Err(e) = run_game_monitor(
            app_handle_clone,
            db,
            time_tracking_mode,
            game_id,
            process_id,
            detection_dir,
        )
        .await
        {
            error!("游戏监控任务 (game_id: {}) 出错: {}", game_id, e);
        }
    });
}

// ============================================================================
// 核心监控逻辑
// ============================================================================

/// 实际执行游戏监控的核心循环
///
/// 使用事件驱动架构：
/// - Hook 线程：实时监听前台窗口变化，更新共享状态
/// - 主循环：每秒读取共享状态，累计游戏时间，无重量级 API 调用
///
/// # Arguments
/// * `app_handle` - Tauri 应用句柄
/// * `game_id` - 游戏 ID
/// * `initial_pid` - 初始监控的进程 PID
/// * `detection_dir` - 游戏检测目录
/// * `sys` - System 实例的可变引用，用于进程信息查询
///
/// # 返回值
/// 成功返回 `Ok(())`，失败返回包含错误信息的 `Err(String)`
///
/// # 工作流程
/// 1. 创建共享状态、停止信号和候选进程集合
/// 2. 注册监控会话并启动 Hook 线程
/// 3. 等待 3 秒让游戏充分启动
/// 4. 主循环每秒检查状态并累计时间
/// 5. 进程失活时触发重新扫描
/// 6. 会话结束时发送结束事件
async fn run_game_monitor<R: Runtime>(
    app_handle: AppHandle<R>,
    db: DatabaseConnection,
    time_tracking_mode: TimeTrackingMode,
    game_id: u32,
    initial_pid: u32,
    detection_dir: String,
) -> Result<(), String> {
    let mut accumulated_seconds = 0u64;
    let start_time = get_timestamp();

    // 先用初始进程创建会话；目录扫描仍在原有 3 秒等待后执行。
    let mut candidate_pids_set = HashSet::new();
    if is_process_running(initial_pid) {
        candidate_pids_set.insert(initial_pid);
    }
    let shared_candidate_pids = Arc::new(RwLock::new(candidate_pids_set.clone()));
    let monitor_state = Arc::new(RwLock::new(MonitorState::new(initial_pid)));
    let stop_signal = Arc::new(AtomicBool::new(false));

    // 注册会话到全局管理器
    register_session(
        game_id,
        ActiveSession {
            stop_signal: stop_signal.clone(),
            candidate_pids: shared_candidate_pids.clone(),
            monitor_state: monitor_state.clone(),
        },
    );

    // 创建守卫，确保退出时清理
    let _hook_guard = HookGuard::new(stop_signal.clone());

    // 启动 Hook 线程（使用 tokio::task::spawn_blocking 统一运行时）
    start_foreground_hook(
        monitor_state.clone(),
        shared_candidate_pids.clone(),
        detection_dir.clone(),
        stop_signal.clone(),
    );

    info!(
        "开始监控游戏: ID={}, 初始 PID={}, 候选进程组={:?}, 游戏目录={}",
        game_id, initial_pid, candidate_pids_set, detection_dir
    );

    // 保留 3 秒启动等待；Hook 已运行，同时轮询停止信号以便立即取消等待。
    debug!("等待 3 秒以便游戏进程充分启动...");
    let startup_wait = tokio::time::sleep(Duration::from_secs(3));
    tokio::pin!(startup_wait);
    let mut stop_check_interval = interval(Duration::from_millis(200));
    stop_check_interval.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = &mut startup_wait => break,
            _ = stop_check_interval.tick() => {
                if stop_signal.load(Ordering::Acquire) {
                    debug!("启动等待期间收到停止信号，结束监控游戏 {}", game_id);
                    break;
                }
            }
        }
    }

    // 合并等待期间出现的目录进程，不覆盖 Hook 已发现的候选 PID。
    if !stop_signal.load(Ordering::Acquire) {
        shared_candidate_pids
            .write()
            .extend(get_all_candidate_pids(&detection_dir));
    }

    // 获取当前最佳 PID
    let best_pid = monitor_state.read().best_pid;

    // 通知前端会话开始
    if !stop_signal.load(Ordering::Acquire)
        && let Err(error) = app_handle.emit(
            "game-session-started",
            json!({ "gameId": game_id, "processId": best_pid, "startTime": start_time }),
        )
    {
        warn!("无法发送 game-session-started 事件: {error}");
    }

    let mut consecutive_failures = 0u32;
    let mut last_best_pid = best_pid;
    let mut empty_since = None;

    // 创建精确的 1 秒间隔定时器
    let mut tick_interval = interval(Duration::from_secs(MONITOR_CHECK_INTERVAL_SECS));
    tick_interval.set_missed_tick_behavior(MissedTickBehavior::Skip);

    // 主监控循环
    loop {
        tick_interval.tick().await;

        // 检查停止信号（支持外部停止）
        if stop_signal.load(Ordering::Acquire) {
            debug!("收到停止信号，结束监控游戏 {}", game_id);
            break;
        }

        // 读取共享状态（使用 RwLock 读锁，不会阻塞 Hook 线程的写操作太久）
        let (is_foreground, current_best_pid, has_started) = {
            let state = monitor_state.read();
            (state.is_foreground, state.best_pid, state.has_started)
        };

        // 检查当前最佳 PID 是否还在运行
        let best_pid_running = is_process_running(current_best_pid);

        if !best_pid_running {
            consecutive_failures += 1;
            debug!(
                "最佳进程 {} 检查失败次数: {}/{}",
                current_best_pid, consecutive_failures, MAX_CONSECUTIVE_FAILURES
            );

            if consecutive_failures >= MAX_CONSECUTIVE_FAILURES {
                warn!("最佳进程 {} 已失活，触发重新扫描", current_best_pid);

                // 触发目录扫描，获取最新的候选 PID 列表
                let new_candidate_pids_vec = get_all_candidate_pids(&detection_dir);

                if new_candidate_pids_vec.is_empty() {
                    shared_candidate_pids.write().clear();
                    monitor_state.write().is_foreground = false;

                    if !has_started {
                        let empty_started_at = empty_since.get_or_insert_with(Instant::now);
                        if empty_started_at.elapsed()
                            < Duration::from_secs(EMPTY_PROCESS_TIMEOUT_SECS)
                        {
                            debug!("游戏尚未确认启动，目录持续无活动进程，继续等待");
                            consecutive_failures = 0;
                            continue;
                        }

                        info!(
                            "游戏目录连续 {} 秒无活动进程，结束监控",
                            EMPTY_PROCESS_TIMEOUT_SECS
                        );
                        break;
                    }

                    info!("未找到可切换的活动进程，结束监控会话");
                    break;
                }

                empty_since = None;

                // 更新共享的候选列表
                let new_candidate_pids_set: HashSet<u32> =
                    new_candidate_pids_vec.into_iter().collect();
                let new_best_pid = *new_candidate_pids_set.iter().next().unwrap();

                // 更新候选 PID 列表
                {
                    let mut pids = shared_candidate_pids.write();
                    *pids = new_candidate_pids_set;
                }

                // 更新监控状态
                {
                    let mut state = monitor_state.write();
                    state.best_pid = new_best_pid;
                    state.is_foreground = false;
                }

                debug!("成功切换到新的最佳进程 PID: {}", new_best_pid);
                consecutive_failures = 0;
                last_best_pid = new_best_pid;
                continue;
            }
        } else {
            // 最佳 PID 仍在运行，连续空窗已被打断
            empty_since = None;

            // 最佳 PID 仍在运行，重置失败计数
            consecutive_failures = 0;

            // 如果 best_pid 变化了，记录日志
            if current_best_pid != last_best_pid {
                debug!("检测到进程切换: {} -> {}", last_best_pid, current_best_pid);
                last_best_pid = current_best_pid;
            }

            // 前台判定：仅检查共享状态（性能优化的关键）
            if is_foreground {
                accumulated_seconds += 1;
                super::session::record_activity(game_id, accumulated_seconds);

                // 发送时间更新
                if accumulated_seconds > 0
                    && accumulated_seconds.is_multiple_of(TIME_UPDATE_INTERVAL_SECS)
                {
                    let minutes = accumulated_seconds / 60;
                    if let Err(error) = app_handle.emit(
                        "game-time-update",
                        json!({
                            "gameId": game_id,
                            "totalMinutes": minutes,
                            "totalSeconds": accumulated_seconds,
                            "startTime": start_time,
                            "currentTime": get_timestamp(),
                            "processId": current_best_pid
                        }),
                    ) {
                        warn!("无法发送 game-time-update 事件: {error}");
                    }
                }
            }
        }
    }

    // 清理会话注册
    unregister_session(game_id);
    let confirmed_started = monitor_state.read().has_started;

    finalize_monitored_session(
        &app_handle,
        &db,
        MonitoredSession {
            time_tracking_mode,
            game_id,
            process_id: last_best_pid,
            start_time,
            end_time: get_timestamp(),
            accumulated_seconds,
            confirmed_started,
        },
    )
    .await;

    Ok(())
}

// ============================================================================
// Hook 线程 - 前台窗口监听
// ============================================================================

/// 启动前台窗口变化的 Hook 线程（Windows 平台）
///
/// 使用 tokio::task::spawn_blocking 在阻塞线程池中运行，与 Tokio 运行时统一管理。
///
/// # Arguments
/// * `state` - 线程安全的共享监控状态
/// * `candidate_pids` - 共享的候选 PID 列表
/// * `game_directory` - 游戏目录路径，用于检测逃逸进程（Steam 启动等场景）
/// * `app_handle` - Tauri 应用句柄，用于发送进程切换事件
/// * `game_id` - 游戏 ID
/// * `stop_signal` - 停止信号，用于通知线程停止运行
///
/// # Hook 逻辑
/// 1. 每 200ms 检查一次前台窗口
/// 2. 获取前台窗口的 PID
/// 3. 检查 PID 是否在已知的候选列表中
/// 4. 如果不在，检查其可执行文件路径是否在游戏目录下（逃逸检测）
/// 5. 更新共享状态：is_foreground、best_pid，并将新进程加入候选列表
fn start_foreground_hook(
    state: Arc<RwLock<MonitorState>>,
    candidate_pids: Arc<RwLock<HashSet<u32>>>,
    game_directory: String,
    stop_signal: Arc<AtomicBool>,
) {
    // 使用 tokio::task::spawn_blocking 统一运行时管理
    tokio::task::spawn_blocking(move || {
        debug!("前台窗口 Hook 线程已启动");

        let mut foreground_cache = ForegroundProcessCache::default();

        // 双重路径预处理：原始路径 + 真实物理规范化路径（如果可获取）
        let canonical_game_dir = std::fs::canonicalize(&game_directory)
            .ok()
            .map(|p| p.to_string_lossy().to_string());

        // 主循环：检查停止信号
        while !stop_signal.load(Ordering::Acquire) {
            // 200ms 检查一次，平衡响应速度和性能
            std::thread::sleep(Duration::from_millis(200));

            update_foreground_state(
                &state,
                &candidate_pids,
                &game_directory,
                canonical_game_dir.as_deref(),
                &mut foreground_cache,
                get_foreground_pid(),
            );
        }

        debug!("前台窗口 Hook 线程已停止");
    });
}

/// 获取当前前台窗口所属的进程 PID。
fn get_foreground_pid() -> Option<u32> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }

        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        (pid != 0).then_some(pid)
    }
}

/// 根据当前前台 PID 更新单个游戏会话的状态。
fn update_foreground_state(
    state: &RwLock<MonitorState>,
    candidate_pids: &RwLock<HashSet<u32>>,
    game_directory: &str,
    canonical_game_dir: Option<&str>,
    foreground_cache: &mut ForegroundProcessCache,
    foreground_pid: Option<u32>,
) {
    let Some(new_pid) = foreground_pid else {
        // 无有效窗口时同时失效 PID 缓存，确保同一 PID 恢复后会重新判断。
        *foreground_cache = ForegroundProcessCache::default();
        state.write().is_foreground = false;
        return;
    };

    // 候选集会被主监控循环更新，因此必须先检查候选集，再按 PID 去重。
    if candidate_pids.read().contains(&new_pid) {
        *foreground_cache = ForegroundProcessCache {
            last_pid: Some(new_pid),
            ..Default::default()
        };
        let mut session_state = state.write();
        session_state.is_foreground = true;
        session_state.mark_started();
        if session_state.best_pid != new_pid {
            session_state.best_pid = new_pid;
            debug!("前台窗口切换到已知游戏进程: PID {}", new_pid);
        }
        return;
    }

    // 成功查询过的 PID 继续去重；查询失败时允许有限次重试，避免临时失败导致持续漏计。
    if foreground_cache.last_pid == Some(new_pid) {
        if foreground_cache.path_query_failures == 0
            || foreground_cache.path_query_failures > MAX_FOREGROUND_PATH_QUERY_RETRIES
            || foreground_cache
                .last_path_query_at
                .is_some_and(|last_query_at| {
                    last_query_at.elapsed()
                        < Duration::from_secs(FOREGROUND_PATH_QUERY_RETRY_INTERVAL_SECS)
                })
        {
            return;
        }
    } else {
        *foreground_cache = ForegroundProcessCache {
            last_pid: Some(new_pid),
            ..Default::default()
        };
    }

    if let Some(exe_path) = get_process_executable_path(new_pid) {
        foreground_cache.path_query_failures = 0;
        foreground_cache.last_path_query_at = None;
        let exe_path_str = exe_path.to_string_lossy();
        let mut matches = is_sub_path_ignore_case(&exe_path_str, game_directory);
        if !matches && let Some(canonical_game_dir) = canonical_game_dir {
            matches = is_sub_path_ignore_case(&exe_path_str, canonical_game_dir);
        }

        if matches {
            info!(
                "检测到新的游戏进程（逃逸）: PID {}, 路径: {}",
                new_pid, exe_path_str
            );
            candidate_pids.write().insert(new_pid);

            let mut session_state = state.write();
            session_state.is_foreground = true;
            session_state.best_pid = new_pid;
            session_state.mark_started();
            return;
        }
    } else {
        foreground_cache.path_query_failures += 1;
        foreground_cache.last_path_query_at = Some(Instant::now());
    }

    state.write().is_foreground = false;
}

// ============================================================================
// 进程管理 - 进程查询与检测
// ============================================================================

/// 判断在忽略大小写的情况下，`path` 是否为 `base_dir` 或其子路径
///
/// 这个函数除了忽略大写字母外，还会处理类似于 `"C:\Games\Game2"` 误匹配为 `"C:\Games\Game"`
fn is_sub_path_ignore_case(path: &str, base_dir: &str) -> bool {
    let path_bytes = path.as_bytes();
    let base_bytes = base_dir.as_bytes();
    let path_len = path_bytes.len();
    let base_len = base_bytes.len();

    if path_len < base_len {
        return false;
    }

    if !path_bytes[..base_len].eq_ignore_ascii_case(base_bytes) {
        return false;
    }

    if path_len == base_len {
        return true;
    }

    // base_dir 自身以分隔符结尾（比如根目录 C:\）
    if base_dir.ends_with('\\') || base_dir.ends_with('/') {
        return true;
    }

    // 否则，确保匹配部分的下一个字符是路径分隔符
    let next_char = path_bytes[base_len];
    next_char == b'\\' || next_char == b'/'
}
// ============================================================================

/// 获取当前所有候选的游戏进程 PID 列表
///
/// 从游戏目录下扫描所有进程，自动过滤掉管理器自身。
///
/// # Arguments
/// * `detection_dir` - 游戏检测目录
///
/// # Returns
/// 返回所有候选 PID 的列表，如果没有找到则返回空列表
fn get_all_candidate_pids(detection_dir: &str) -> Vec<u32> {
    let manager_pid = std::process::id();

    let candidate_pids: Vec<u32> = get_processes_in_directory(detection_dir)
        .into_iter()
        .filter(|&pid| pid != manager_pid)
        .collect();

    if candidate_pids.is_empty() {
        debug!(
            "未通过路径 '{}' 找到匹配的进程（已排除管理器）",
            detection_dir
        );
    } else {
        debug!(
            "找到 {} 个候选进程: {:?}",
            candidate_pids.len(),
            candidate_pids
        );
    }

    candidate_pids
}

/// 用 Windows ToolHelp API 枚举所有运行进程，返回可执行路径在目标目录下的进程 PID 列表
///
/// 复用文件内已有的 `get_process_executable_path()` 获取路径，替代 sysinfo。
///
/// # Arguments
/// * `detection_dir` - 游戏检测目录
///
/// # Returns
/// 返回该目录及子目录下所有正在运行进程的 PID 列表
fn get_processes_in_directory(detection_dir: &str) -> Vec<u32> {
    let target_dir = Path::new(detection_dir);
    if !target_dir.is_dir() {
        warn!("检测目录不存在或不是目录: {}", detection_dir);
        return Vec::new();
    }

    // 双重路径预处理：保留原始字符串 + 尝试获取物理真实规范化路径
    let target_str = target_dir.to_string_lossy().to_string();
    let canonical_target_str = std::fs::canonicalize(target_dir)
        .ok()
        .map(|p| p.to_string_lossy().to_string());

    let mut pids = Vec::new();

    unsafe {
        // 创建进程快照
        let snapshot = match CreateToolhelp32Snapshot(
            CREATE_TOOLHELP_SNAPSHOT_FLAGS(0x00000002), // TH32CS_SNAPPROCESS
            0,
        ) {
            Ok(h) if !h.is_invalid() => h,
            _ => {
                warn!("CreateToolhelp32Snapshot 失败");
                return Vec::new();
            }
        };

        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };

        // 遍历所有进程
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                let pid = entry.th32ProcessID;
                // 通过复用已有函数获取进程的完整可执行路径

                if pid > 0
                    && let Some(exe_path) = get_process_executable_path(pid)
                    && let Some(process_dir) = exe_path.parent()
                {
                    let process_str = process_dir.to_string_lossy();

                    // 双重无开销短路匹配
                    let mut matches = is_sub_path_ignore_case(&process_str, &target_str);
                    if !matches && let Some(canon_str) = &canonical_target_str {
                        matches = is_sub_path_ignore_case(&process_str, canon_str);
                    }

                    if matches {
                        pids.push(pid);
                    }
                }

                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }

        let _ = CloseHandle(snapshot);
    }

    debug!("找到进程目录下的进程 PID 列表: {:?}", pids);
    pids
}

/// 检查指定 PID 的进程是否仍在运行（Windows 平台）
///
/// 使用 Windows API 的 `OpenProcess` 和 `GetExitCodeProcess` 来检查进程状态。
/// 使用最小权限 `PROCESS_QUERY_LIMITED_INFORMATION` 以提高兼容性。
///
/// # Arguments
/// * `pid` - 要检查的进程 PID
///
/// # Returns
/// 如果进程仍在运行（退出码为 STILL_ACTIVE = 259），返回 `true`，否则返回 `false`
pub fn is_process_running(pid: u32) -> bool {
    unsafe {
        let handle_result = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid);

        if let Ok(handle) = handle_result {
            if handle.is_invalid() {
                return false;
            }
            let mut exit_code: u32 = 0;
            let success = GetExitCodeProcess(handle, &mut exit_code).is_ok();
            CloseHandle(handle).ok();
            // STILL_ACTIVE = 259
            success && exit_code == 259
        } else {
            false
        }
    }
}

/// 强制终止指定 PID 的进程（Windows 平台）
///
/// # Arguments
/// * `pid` - 要终止的进程 PID
///
/// # Returns
/// 成功返回 `Ok(())`，失败返回错误信息
pub fn terminate_process(pid: u32) -> Result<(), String> {
    unsafe {
        let handle = OpenProcess(PROCESS_TERMINATE, false, pid)
            .map_err(|e| format!("无法打开进程 {}: {}", pid, e))?;

        if handle.is_invalid() {
            return Err(format!("进程 {} 句柄无效", pid));
        }

        let result = TerminateProcess(handle, 1);
        CloseHandle(handle).ok();

        result.map_err(|e| format!("终止进程 {} 失败: {}", pid, e))
    }
}

/// 获取进程的可执行文件路径（Windows 平台）
///
/// # Arguments
/// * `pid` - 进程 PID
///
/// # Returns
/// 如果成功，返回进程的可执行文件完整路径
fn get_process_executable_path(pid: u32) -> Option<std::path::PathBuf> {
    use windows::core::PWSTR;

    unsafe {
        let handle = match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(h) => h,
            Err(e) => {
                // 区分错误类型：ACCESS_DENIED 通常是权限不足，其他可能是进程不存在
                let error_code = e.code().0;
                if error_code == 0x80070005u32 as i32 {
                    // ERROR_ACCESS_DENIED
                    // debug!("无权访问进程 {} 的路径（可能是系统/保护进程）", pid);
                } else {
                    debug!("无法打开进程 {} (错误码: 0x{:X})", pid, error_code);
                }
                return None;
            }
        };

        if handle.is_invalid() {
            return None;
        }

        let mut buffer = vec![0u16; 1024];
        let mut size = buffer.len() as u32;

        let result = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut size,
        );
        let _ = CloseHandle(handle);

        if result.is_ok() && size > 0 {
            let path = String::from_utf16_lossy(&buffer[..size as usize]);
            Some(std::path::PathBuf::from(path))
        } else {
            debug!("获取进程 {} 的路径失败", pid);
            None
        }
    }
}

// ============================================================================
// 工具函数
// ============================================================================

/// 获取当前的 Unix 时间戳（秒）
///
/// # Returns
/// 返回当前时间的 Unix 时间戳（秒）
///
/// # Panics
/// 如果系统时间早于 UNIX_EPOCH（1970-01-01 00:00:00 UTC），会 panic
fn get_timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("系统时间错误: 时间回溯")
        .as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    static NEXT_TEST_GAME_ID: AtomicU32 = AtomicU32::new(u32::MAX);

    fn next_test_game_id() -> u32 {
        NEXT_TEST_GAME_ID.fetch_sub(1, std::sync::atomic::Ordering::Relaxed)
    }

    #[test]
    fn same_pid_recovers_after_foreground_becomes_unavailable() {
        let state = RwLock::new(MonitorState::new(123));
        let candidate_pids = RwLock::new(HashSet::from([123]));
        let mut foreground_cache = ForegroundProcessCache::default();

        assert!(!state.read().has_started);

        update_foreground_state(
            &state,
            &candidate_pids,
            "C:\\Games\\Example",
            None,
            &mut foreground_cache,
            Some(123),
        );
        assert!(state.read().is_foreground);
        assert!(state.read().has_started);

        update_foreground_state(
            &state,
            &candidate_pids,
            "C:\\Games\\Example",
            None,
            &mut foreground_cache,
            None,
        );
        assert!(!state.read().is_foreground);
        assert!(state.read().has_started);
        assert_eq!(foreground_cache.last_pid, None);

        update_foreground_state(
            &state,
            &candidate_pids,
            "C:\\Games\\Example",
            None,
            &mut foreground_cache,
            Some(123),
        );
        assert!(state.read().is_foreground);
    }

    #[test]
    fn same_pid_is_rechecked_after_becoming_candidate() {
        let state = RwLock::new(MonitorState::new(1));
        let candidate_pids = RwLock::new(HashSet::new());
        // 模拟该 PID 已按非游戏进程处理，但随后被主监控循环加入候选集。
        let mut foreground_cache = ForegroundProcessCache {
            last_pid: Some(123),
            ..Default::default()
        };
        candidate_pids.write().insert(123);

        update_foreground_state(
            &state,
            &candidate_pids,
            "C:\\Games\\Example",
            None,
            &mut foreground_cache,
            Some(123),
        );

        let state = state.read();
        assert!(state.is_foreground);
        assert_eq!(state.best_pid, 123);
        assert!(state.has_started);
    }

    #[tokio::test]
    async fn stopping_missing_session_is_successful() {
        let game_id = next_test_game_id();
        unregister_session(game_id);

        assert_eq!(stop_game_session(game_id).await, Ok(0));
    }

    #[tokio::test]
    async fn stopping_empty_session_sets_stop_signal() {
        let game_id = next_test_game_id();
        let stop_signal = Arc::new(AtomicBool::new(false));
        register_session(
            game_id,
            ActiveSession {
                stop_signal: stop_signal.clone(),
                candidate_pids: Arc::new(RwLock::new(HashSet::new())),
                monitor_state: Arc::new(RwLock::new(MonitorState::new(0))),
            },
        );

        let result = stop_game_session(game_id).await;
        unregister_session(game_id);

        assert_eq!(result, Ok(0));
        assert!(stop_signal.load(Ordering::Acquire));
    }

    #[tokio::test]
    async fn magpie_requires_live_foreground_session() {
        let game_id = next_test_game_id();
        let stop_signal = Arc::new(AtomicBool::new(false));
        let mut state = MonitorState::new(std::process::id());
        state.has_started = true;
        state.is_foreground = true;
        register_session(
            game_id,
            ActiveSession {
                stop_signal: stop_signal.clone(),
                candidate_pids: Arc::new(RwLock::new(HashSet::new())),
                monitor_state: Arc::new(RwLock::new(state)),
            },
        );

        let ready = wait_for_game_foreground(game_id).await;
        stop_signal.store(true, Ordering::Release);
        let ready_after_stop = is_game_foreground(game_id);
        unregister_session(game_id);

        assert!(ready);
        assert!(!ready_after_stop);
    }
}
