use std::path::PathBuf;
use std::sync::{Arc, LazyLock, OnceLock};
use std::time::Duration;

use reinacli::{
    Change, Endpoint, Envelope, MAX_REQUEST_BYTES, MAX_RESPONSE_BYTES, PROTOCOL_VERSION, Request,
    Response,
};
use sea_orm::DatabaseConnection;
use tauri::async_runtime::JoinHandle;
use tauri::{AppHandle, Emitter, Listener, Manager};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, RwLock, RwLockWriteGuard, watch};

static SERVER: OnceLock<Mutex<Option<Runtime>>> = OnceLock::new();

#[derive(Clone, Copy, Default, serde::Serialize)]
pub struct Revision {
    games: u64,
    collections: u64,
    stats: u64,
}

impl Revision {
    fn record(&mut self, change: Change) {
        match change {
            Change::Games => self.games += 1,
            Change::Collections => self.collections += 1,
            Change::Statistics => self.stats += 1,
            Change::All => {
                self.games += 1;
                self.collections += 1;
                self.stats += 1;
            }
        }
    }
}

static REVISION: LazyLock<parking_lot::Mutex<Revision>> = LazyLock::new(Default::default);

#[tauri::command]
pub fn get_cli_revision() -> Revision {
    *REVISION.lock()
}

static DATABASE_GATE: LazyLock<Arc<RwLock<()>>> = LazyLock::new(|| Arc::new(RwLock::new(())));

struct Runtime {
    stop: watch::Sender<bool>,
    task: JoinHandle<()>,
    path: PathBuf,
}

/// 导入与冷备份先阻止 CLI 数据访问，再取得备份锁，避免相反锁序造成死锁。
pub(crate) async fn pause_database() -> RwLockWriteGuard<'static, ()> {
    DATABASE_GATE.write().await
}

pub(crate) async fn start(app: AppHandle, db: DatabaseConnection) -> Result<(), String> {
    let mut runtime = SERVER.get_or_init(|| Mutex::new(None)).lock().await;
    if runtime.is_some() {
        return Err("CLI 服务已经启动".into());
    }
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .map_err(|e| e.to_string())?;
    let mut random = [0u8; 32];
    getrandom::fill(&mut random).map_err(|e| format!("生成 CLI 令牌失败: {e}"))?;
    let token: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    let endpoint = Endpoint {
        version: PROTOCOL_VERSION,
        port: listener.local_addr().map_err(|e| e.to_string())?.port(),
        token: token.clone(),
    };
    let path = reinacli::endpoint_path()?;
    publish_endpoint(&path, &endpoint)?;
    let (stop, receiver) = watch::channel(false);
    let task = tauri::async_runtime::spawn(async move {
        serve(
            listener,
            token,
            db,
            receiver,
            DATABASE_GATE.clone(),
            Some(app.clone()),
            move |change| {
                REVISION.lock().record(change);
                if let Err(error) = app.emit("cli-data-changed", ()) {
                    log::warn!("CLI 写入成功，但通知界面失败: {error}");
                }
            },
        )
        .await;
    });
    *runtime = Some(Runtime { stop, task, path });
    Ok(())
}

pub(crate) async fn shutdown() {
    let mut runtime = SERVER.get_or_init(|| Mutex::new(None)).lock().await;
    if let Some(server) = runtime.take() {
        let _ = server.stop.send(true);
        // 不取消已进入业务服务的写入，等待其完成后才允许关闭数据库。
        if let Err(error) = server.task.await {
            log::warn!("CLI 服务退出失败: {error}");
        }
        if let Err(error) = std::fs::remove_file(server.path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            log::warn!("清理 CLI 连接信息失败: {error}");
        }
    }
}

fn publish_endpoint(path: &std::path::Path, endpoint: &Endpoint) -> Result<(), String> {
    use std::io::Write;
    let parent = path.parent().ok_or("CLI 连接信息路径无效")?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let temporary = parent.join(format!(".reinacli-{}.tmp", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let result = (|| {
        let mut file = options.open(&temporary).map_err(|e| e.to_string())?;
        file.write_all(&serde_json::to_vec(endpoint).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;
        drop(file);
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
        std::fs::rename(&temporary, path).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(temporary);
    }
    result
}

async fn read_request(stream: &mut TcpStream) -> Result<Envelope, String> {
    let size = stream.read_u32().await.map_err(|_| "无法读取请求长度")? as usize;
    if size == 0 || size > MAX_REQUEST_BYTES {
        return Err("请求长度无效".into());
    }
    let mut bytes = vec![0; size];
    stream
        .read_exact(&mut bytes)
        .await
        .map_err(|_| "请求内容不完整")?;
    serde_json::from_slice(&bytes).map_err(|_| "请求结构无效".into())
}

async fn write_response(stream: &mut TcpStream, response: Response) -> Result<(), String> {
    let mut bytes = serde_json::to_vec(&response).map_err(|e| e.to_string())?;
    if bytes.len() > MAX_RESPONSE_BYTES {
        bytes = serde_json::to_vec(&Response::error(
            "response_too_large",
            "响应超过上限，请缩小查询范围；写操作结果请重新查询确认",
        ))
        .map_err(|e| e.to_string())?;
    }
    stream
        .write_u32(bytes.len() as u32)
        .await
        .map_err(|e| e.to_string())?;
    stream.write_all(&bytes).await.map_err(|e| e.to_string())
}

pub(super) fn restore_response(
    result: crate::backup::database::ImportResult,
    recovery: &mut Option<String>,
) -> (Response, bool) {
    if result.success {
        return (
            Response::Ok {
                data: serde_json::json!(result),
            },
            result.restart_required,
        );
    }
    let mut message = result.message;
    if let Some(backup) = result.backup_path {
        message.push_str(&format!("\n保护备份位置：{backup}"));
    }
    if let Some(path) = result.recovery_path {
        message.push_str(&format!("\n请用 app quit 关闭应用后手动恢复旧数据，恢复前不要重启或重新导入。\n旧数据库位置：{path}"));
        if let Some(covers) = result.covers_recovery_path {
            message.push_str(&format!("\n旧自定义封面位置：{covers}"));
        }
        *recovery = Some(message.clone());
        return (Response::error("manual_recovery_required", message), false);
    }
    (
        Response::error("operation_failed", message),
        result.restart_required,
    )
}

async fn quit(app: &AppHandle, stop: &mut watch::Receiver<bool>) -> Result<(), String> {
    let _window = crate::lifecycle::WINDOW_CREATION.lock().await;
    if crate::game::monitor::has_sessions()
        || app.state::<crate::install::TaskRuntimeState>().is_busy()
    {
        return Err("有游戏或安装任务正在运行，无法退出".into());
    }
    if let Some(window) = app.get_webview_window("main") {
        crate::backup::common::ensure_database_backup_available()?;
        // GUI 持有退出备份偏好，只能通过正常退出流程关闭窗口。
        let (send, mut receive) = tokio::sync::mpsc::unbounded_channel();
        let listener = app.listen("cli-quit-result", move |event| {
            let _ = send.send(event.payload() == "true");
        });
        let result = async {
            window.emit("cli-quit", ()).map_err(|e| e.to_string())?;
            tokio::select! {
                _ = stop.changed() => return Ok(()),
                ack = tokio::time::timeout(Duration::from_secs(5), receive.recv()) => {
                    if !matches!(ack, Ok(Some(true))) {
                        return Err("界面未就绪或正在执行其他操作，无法确认退出".into());
                    }
                }
            }
            tokio::select! {
                _ = stop.changed() => Ok(()),
                _ = receive.recv() => Err("界面取消退出或退出失败".into()),
                _ = tokio::time::sleep(Duration::from_secs(1790)) => Err("等待退出超时，请查询主程序状态".into()),
            }
        }
        .await;
        app.unlisten(listener);
        result
    } else if crate::lifecycle::is_headless(std::env::args_os()) {
        app.exit(0);
        let _ = stop.changed().await;
        Ok(())
    } else {
        Err("主窗口尚未就绪".into())
    }
}

fn recovery_status(request: &Request, message: String) -> Response {
    if matches!(request, Request::AppStatus) {
        Response::Ok {
            data: serde_json::json!({
                "running":true, "gui":false, "visible":false, "headless":true,
                "game_busy":false, "install_busy":false, "manual_recovery_required":message
            }),
        }
    } else {
        Response::error("manual_recovery_required", message)
    }
}

pub(super) async fn serve(
    listener: TcpListener,
    token: String,
    db: DatabaseConnection,
    mut stop: watch::Receiver<bool>,
    gate: Arc<RwLock<()>>,
    app: Option<AppHandle>,
    changed: impl Fn(Change) + Send,
) {
    // 并发收帧，限制未认证连接和排队请求的内存占用。写入按完整请求入队顺序串行执行。
    let (send, mut queue) = tokio::sync::mpsc::channel(8);
    let recovery = Arc::new(parking_lot::Mutex::new(None::<String>));
    let accept = async {
        let mut connections = tokio::task::JoinSet::new();
        loop {
            let accepted = tokio::select! {
                _ = connections.join_next(), if !connections.is_empty() => continue,
                accepted = listener.accept(), if connections.len() < 8 => accepted,
            };
            let (mut stream, _) = match accepted {
                Ok(pair) => pair,
                Err(error) => {
                    log::warn!("CLI 接收请求失败: {error}");
                    break;
                }
            };
            let token = token.clone();
            let send = send.clone();
            let db = db.clone();
            let app = app.clone();
            let recovery = recovery.clone();
            connections.spawn(async move {
                let Ok(Ok(envelope)) =
                    tokio::time::timeout(Duration::from_secs(3), read_request(&mut stream)).await
                else {
                    return;
                };
                let response = if envelope.version != PROTOCOL_VERSION || envelope.token != token {
                    Response::error("unauthorized", "连接令牌无效或协议版本不匹配")
                } else if matches!(
                    envelope.request,
                    Request::Ping | Request::AppStatus | Request::GamesRunning
                ) {
                    // 纯运行时查询不访问数据库，备份、退出和慢写入期间仍可响应。
                    let message = recovery.lock().clone();
                    if let Some(message) = message {
                        recovery_status(&envelope.request, message)
                    } else {
                        match super::dispatch::execute_with_app(&db, envelope.request, app.as_ref())
                            .await
                        {
                            Ok(data) => Response::Ok { data },
                            Err(message) => Response::error("operation_failed", message),
                        }
                    }
                } else {
                    // 短暂吸收突发请求，队列满时及时释放收帧名额给状态查询。
                    match tokio::time::timeout(Duration::from_millis(250), send.reserve()).await {
                        Ok(Ok(slot)) => {
                            slot.send((stream, envelope.request));
                            return;
                        }
                        _ => Response::error("server_busy", "请求队列已满，请稍后重试"),
                    }
                };
                let _ = tokio::time::timeout(
                    Duration::from_secs(3),
                    write_response(&mut stream, response),
                )
                .await;
            });
        }
    };
    let process = async {
        let mut reads = tokio::task::JoinSet::new();
        loop {
            if *stop.borrow() {
                break;
            }
            let (mut stream, request) = tokio::select! {
                biased;
                _ = stop.changed() => break,
                _ = reads.join_next(), if !reads.is_empty() => continue,
                item = queue.recv() => match item { Some(item) => item, None => break },
            };
            if matches!(request, Request::AppQuit) {
                // 等待退出时不能持有数据库读许可，退出冷备份需要独占访问。
                let response = match &app {
                    Some(app) => match quit(app, &mut stop).await {
                        Ok(()) => Response::Ok {
                            data: serde_json::json!({"running":false}),
                        },
                        Err(error) => Response::error("quit_failed", error),
                    },
                    None => Response::error("quit_failed", "主程序未就绪"),
                };
                let _ = tokio::time::timeout(
                    Duration::from_secs(3),
                    write_response(&mut stream, response),
                )
                .await;
                continue;
            }
            let change = request.change();
            let mut exit_after_reply = false;
            let mut guard = None;
            // 回滚失败时保留实例和恢复提示，直到用户主动退出。
            let message = recovery.lock().clone();
            let response = if let Some(message) = message {
                Response::error("manual_recovery_required", message)
            } else if let Request::DatabaseRestore { path, confirm } = request {
                // 还原自行获取独占许可，不能持有读许可。
                match super::dispatch::restore(&db, app.as_ref(), path, confirm).await {
                    Ok(result) => {
                        let (response, exit) = restore_response(result, &mut recovery.lock());
                        exit_after_reply = exit;
                        response
                    }
                    Err(message) => Response::error("operation_failed", message),
                }
            } else {
                guard = Some(tokio::select! {
                    biased;
                    _ = stop.changed() => break,
                    guard = gate.clone().read_owned() => guard,
                });
                match crate::backup::common::ensure_database_backup_available() {
                    Err(error) => Response::error("database_unavailable", error),
                    Ok(())
                        if matches!(
                            request,
                            Request::Scan { .. } | Request::Steam { .. } | Request::Metadata { .. }
                        ) =>
                    {
                        if reads.len() >= 2 {
                            Response::error("scan_busy", "已有两个后台查询正在执行，请稍后重试")
                        } else {
                            let db = db.clone();
                            reads.spawn(async move {
                                let response = match super::dispatch::execute(&db, request).await {
                                    Ok(data) => Response::Ok { data },
                                    Err(message) => Response::error("operation_failed", message),
                                };
                                drop(guard);
                                let _ = tokio::time::timeout(
                                    Duration::from_secs(3),
                                    write_response(&mut stream, response),
                                )
                                .await;
                            });
                            continue;
                        }
                    }
                    Ok(()) => {
                        match super::dispatch::execute_with_app(&db, request, app.as_ref()).await {
                            Ok(data) => {
                                if let Some(change) = change {
                                    changed(change);
                                }
                                Response::Ok { data }
                            }
                            Err(message) => Response::error("operation_failed", message),
                        }
                    }
                }
            };
            drop(guard);
            let _ = tokio::time::timeout(
                Duration::from_secs(3),
                write_response(&mut stream, response),
            )
            .await;
            if exit_after_reply {
                if let Some(app) = &app {
                    app.exit(0);
                }
                break;
            }
        }
        // 停止接收后，先释放只读任务持有的数据库访问许可。
        reads.shutdown().await;
    };
    tokio::pin!(process);
    tokio::select! {
        _ = &mut process => (),
        _ = accept => {
            drop(send);
            process.await;
        }
    }
}
