use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use reinacli::{
    Endpoint, Envelope, MAX_REQUEST_BYTES, MAX_RESPONSE_BYTES, MetadataOperation, PROTOCOL_VERSION,
    Request, Response,
};
use sea_orm::DatabaseConnection;
use serde_json::{Value, json};
use tauri::async_runtime::JoinHandle;
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, RwLock, RwLockWriteGuard, watch};

static SERVER: OnceLock<Mutex<Option<Runtime>>> = OnceLock::new();
static REVISION: AtomicU64 = AtomicU64::new(0);

#[tauri::command]
pub fn get_cli_revision() -> u64 {
    REVISION.load(Ordering::Acquire)
}

static DATABASE_GATE: RwLock<()> = RwLock::const_new(());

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
        let metadata_db = db.clone();
        serve(
            listener,
            token,
            db,
            receiver,
            &DATABASE_GATE,
            |operation| {
                let app = app.clone();
                let db = metadata_db.clone();
                async move {
                    super::metadata::fetch(&app, &db, operation)
                        .await
                        .map_err(|error| error.message)
                }
            },
            || {
                REVISION.fetch_add(1, Ordering::Release);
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

pub(super) async fn serve<F>(
    listener: TcpListener,
    token: String,
    db: DatabaseConnection,
    mut stop: watch::Receiver<bool>,
    gate: &RwLock<()>,
    fetch_metadata: impl Fn(MetadataOperation) -> F + Send + Sync,
    changed: impl Fn() + Send,
) where
    F: Future<Output = Result<Value, String>> + Send,
{
    // 串行执行 CLI 请求；数据库与 GUI 仍共用连接和各业务操作锁。
    loop {
        if *stop.borrow() {
            break;
        }
        let accepted = tokio::select! {
            biased;
            _ = stop.changed() => break,
            accepted = listener.accept() => accepted,
        };
        let (mut stream, _) = match accepted {
            Ok(connection) => connection,
            Err(error) => {
                log::warn!("CLI 接收请求失败: {error}");
                break;
            }
        };
        let incoming = tokio::select! {
            biased;
            _ = stop.changed() => break,
            incoming = tokio::time::timeout(Duration::from_secs(3), read_request(&mut stream)) => incoming,
        };
        let request = match incoming {
            Ok(Ok(envelope)) if envelope.version == PROTOCOL_VERSION && envelope.token == token => {
                envelope.request
            }
            Ok(Ok(_)) => {
                let _ = tokio::time::timeout(
                    Duration::from_secs(3),
                    write_response(
                        &mut stream,
                        Response::error("unauthorized", "连接令牌无效或协议版本不匹配"),
                    ),
                )
                .await;
                continue;
            }
            _ => continue,
        };
        // 在线查询在取得数据库锁之前完成，停机可以中止尚未进入数据库的请求。
        let prepared = tokio::select! {
            biased;
            _ = stop.changed() => break,
            prepared = prepare_request(request, &fetch_metadata) => prepared,
        };
        let response = match prepared {
            Err(error) => Response::error("metadata_failed", error),
            Ok(Prepared::Metadata(data)) => Response::Ok { data },
            Ok(Prepared::Local(request)) => {
                let _guard = tokio::select! {
                    biased;
                    _ = stop.changed() => break,
                    guard = gate.read() => guard,
                };
                let mutation = request.is_mutation();
                match crate::backup::common::ensure_database_backup_available() {
                    Err(error) => Response::error("database_unavailable", error),
                    Ok(()) => match super::dispatch::execute(&db, request).await {
                        Ok(data) => {
                            if mutation {
                                changed();
                            }
                            Response::Ok { data }
                        }
                        Err(message) => Response::error("operation_failed", message),
                    },
                }
            }
        };
        let _ = tokio::time::timeout(
            Duration::from_secs(3),
            write_response(&mut stream, response),
        )
        .await;
    }
}

enum Prepared {
    Local(Request),
    Metadata(Value),
}

async fn prepare_request<F>(
    request: Request,
    fetch_metadata: impl Fn(MetadataOperation) -> F,
) -> Result<Prepared, String>
where
    F: Future<Output = Result<Value, String>>,
{
    let Request::Metadata { operation } = request else {
        return Ok(Prepared::Local(request));
    };
    let MetadataOperation::Match {
        game_id,
        source,
        external_id,
    } = operation
    else {
        return fetch_metadata(operation).await.map(Prepared::Metadata);
    };
    if game_id < 1 {
        return Err("游戏 ID 必须为正整数".into());
    }
    let metadata = fetch_metadata(MetadataOperation::Get {
        source: source.clone(),
        external_id,
    })
    .await?;
    let record = metadata["sources"]
        .as_array()
        .and_then(|records| {
            records.iter().find(|record| {
                record["source"].as_str() == Some(source.as_str()) && record["data"].is_object()
            })
        })
        .ok_or("所选来源没有返回完整元数据")?;
    // 只采用明确选择的来源。其他来源和自定义字段仍由现有局部更新流程保留。
    Ok(Prepared::Local(Request::GameUpdate {
        id: game_id,
        updates: json!({ "id_type": source, "upsert_sources": [record] }),
    }))
}
