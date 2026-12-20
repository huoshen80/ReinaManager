use crate::cli::server;
use crate::database::repository::games_repository::{
    GamesRepository,
    tests::{insert_data, setup_database},
};
use reinacli::{Envelope, MAX_REQUEST_BYTES, PROTOCOL_VERSION, Request, Response};
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{RwLock, watch};

#[test]
fn failed_rollback_keeps_manual_recovery_instructions_after_reply() {
    let mut recovery = None;
    let result = crate::backup::database::ImportResult {
        success: false,
        message: "回滚失败".into(),
        backup_path: Some("safe.7z".into()),
        requires_backup_confirmation: false,
        restart_required: false,
        warning: None,
        recovery_path: Some("old.db".into()),
        covers_recovery_path: Some("old/custom".into()),
        albums_recovery_path: Some("old/albums".into()),
    };
    let (response, exit) = server::restore_response(result, &mut recovery);
    assert!(!exit);
    let Response::Error { code, message } = response else {
        panic!("回滚失败不能返回成功");
    };
    assert_eq!(code, "manual_recovery_required");
    assert_eq!(recovery.as_ref(), Some(&message));
    for item in ["app quit", "old.db", "old/custom", "old/albums", "safe.7z"] {
        assert!(message.contains(item));
    }
}

async fn call(port: u16, token: &str, request: Request) -> Response {
    let mut stream = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
        .await
        .unwrap();
    let bytes = serde_json::to_vec(&Envelope {
        version: PROTOCOL_VERSION,
        token: token.into(),
        request,
    })
    .unwrap();
    stream.write_u32(bytes.len() as u32).await.unwrap();
    stream.write_all(&bytes).await.unwrap();
    let size = stream.read_u32().await.unwrap();
    let mut response = vec![0; size as usize];
    stream.read_exact(&mut response).await.unwrap();
    serde_json::from_slice(&response).unwrap()
}

#[tokio::test]
async fn transport_authenticates_before_writing_and_reports_committed_data() {
    let db = setup_database().await;
    let game = GamesRepository::insert(&db, insert_data("custom", None, vec![]))
        .await
        .unwrap();
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let (stop, receiver) = watch::channel(false);
    let changes = Arc::new(AtomicUsize::new(0));
    let count = changes.clone();
    let server_db = db.clone();
    let task = tokio::spawn(async move {
        server::serve(
            listener,
            "secret".into(),
            server_db,
            receiver,
            Arc::new(RwLock::new(())),
            None,
            move |change| {
                assert_eq!(change, reinacli::Change::Games);
                count.fetch_add(1, Ordering::SeqCst);
            },
        )
        .await;
    });
    // 首个客户端只发送半个帧头，不应阻塞正常客户端。
    let mut stalled = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
        .await
        .unwrap();
    stalled.write_all(&[0, 0]).await.unwrap();
    let ping = tokio::time::timeout(Duration::from_secs(1), call(port, "secret", Request::Ping))
        .await
        .unwrap();
    assert!(matches!(ping, Response::Ok { .. }));
    let update = || Request::GameUpdate {
        id: game.id,
        updates: json!({"custom_data":{"name":"CLI 新名称"}}),
    };
    assert!(
        matches!(call(port,"wrong",update()).await, Response::Error {code,..} if code == "unauthorized")
    );
    let empty = Request::GameUpdate {
        id: game.id,
        updates: json!({"upsert_sources":[]}),
    };
    assert!(matches!(
        call(port, "secret", empty).await,
        Response::Error { .. }
    ));
    assert_eq!(changes.load(Ordering::SeqCst), 0);
    assert!(
        GamesRepository::find_by_id(&db, game.id)
            .await
            .unwrap()
            .unwrap()
            .custom_data
            .is_none()
    );
    let result = call(port, "secret", update()).await;
    assert!(matches!(result,Response::Ok {data} if data["custom_data"]["name"] == "CLI 新名称"));
    assert_eq!(changes.load(Ordering::SeqCst), 1);
    assert!(
        matches!(call(port,"secret",Request::GameGet{id:game.id}).await, Response::Ok {data} if data["custom_data"]["name"] == "CLI 新名称")
    );
    assert_eq!(changes.load(Ordering::SeqCst), 1);
    let created = call(
        port,
        "secret",
        Request::GameCreate {
            game: json!({"custom_data":{"name":"新游戏"}}),
        },
    )
    .await;
    assert!(matches!(created, Response::Ok {data} if data["custom_data"]["name"] == "新游戏"));
    assert_eq!(changes.load(Ordering::SeqCst), 2);
    // 超大帧和浏览器 HTTP 请求必须在反序列化与业务执行之前被丢弃。
    for size in [MAX_REQUEST_BYTES as u32 + 1, u32::from_be_bytes(*b"POST")] {
        let mut stream = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        stream.write_u32(size).await.unwrap();
        assert!(stream.read_u32().await.is_err());
    }
    stop.send(true).unwrap();
    tokio::time::timeout(Duration::from_secs(2), task)
        .await
        .unwrap()
        .unwrap();
    assert!(
        TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn saturated_queue_rejects_excess_work_but_answers_ping() {
    let db = setup_database().await;
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let (stop, receiver) = watch::channel(false);
    let gate = Arc::new(RwLock::new(()));
    let blocked = gate.clone().write_owned().await;
    let server = tokio::spawn(server::serve(
        listener,
        "secret".into(),
        db,
        receiver,
        gate,
        None,
        |_| {},
    ));
    let mut clients = tokio::task::JoinSet::new();
    for id in 1..=12 {
        clients.spawn(async move { call(port, "secret", Request::GameGet { id }).await });
    }
    let reply = tokio::time::timeout(Duration::from_secs(2), clients.join_next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(matches!(reply, Response::Error { code, .. } if code == "server_busy"));
    let ping = tokio::time::timeout(Duration::from_secs(1), call(port, "secret", Request::Ping))
        .await
        .unwrap();
    assert!(matches!(ping, Response::Ok { .. }));
    drop(blocked);
    while let Some(reply) = clients.join_next().await {
        reply.unwrap();
    }
    stop.send(true).unwrap();
    server.await.unwrap();
}

#[tokio::test]
async fn shutdown_finishes_an_inflight_write_instead_of_cancelling_it() {
    let db = setup_database().await;
    let game = GamesRepository::insert(&db, insert_data("custom", None, vec![]))
        .await
        .unwrap();
    let lock = crate::backup::common::acquire_database_backup_operation_lock().await;
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let (stop, receiver) = watch::channel(false);
    let gate = Arc::new(RwLock::new(()));
    let server_gate = gate.clone();
    let server_db = db.clone();
    let mut task = tokio::spawn(async move {
        server::serve(
            listener,
            "secret".into(),
            server_db,
            receiver,
            server_gate,
            None,
            |_| {},
        )
        .await;
    });
    let request = tokio::spawn(async move {
        call(
            port,
            "secret",
            Request::GameUpdate {
                id: game.id,
                updates: json!({"clear":3}),
            },
        )
        .await
    });
    // 业务写入已持有 CLI 访问许可、正在等待备份锁时再请求退出。
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if gate.try_write().is_err() {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let ping = tokio::time::timeout(Duration::from_secs(1), call(port, "secret", Request::Ping))
        .await
        .unwrap();
    assert!(matches!(ping, Response::Ok { .. }));
    stop.send(true).unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(30), &mut task)
            .await
            .is_err()
    );
    drop(lock);
    task.await.unwrap();
    assert!(matches!(request.await.unwrap(),Response::Ok{data} if data["clear"] == 3));
    assert_eq!(
        GamesRepository::find_by_id(&db, game.id)
            .await
            .unwrap()
            .unwrap()
            .clear,
        Some(3)
    );
}
