use super::server;
use crate::database::repository::games_repository::{
    GamesRepository,
    tests::{insert_data, setup_database},
};
use reinacli::{
    Envelope, MAX_REQUEST_BYTES, MetadataOperation, PROTOCOL_VERSION, Request, Response,
};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{RwLock, watch};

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
    let contract: Value =
        serde_json::from_str(include_str!("../metadata/tests/provider_contract.json")).unwrap();
    let details: Vec<_> = contract["cases"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|case| case["operation"] == "get" && case["source"] != "vndb")
        .map(|case| case["expected"].clone())
        .collect();
    let responses = details.clone();
    let server_db = db.clone();
    let task = tokio::spawn(async move {
        server::serve(
            listener,
            "secret".into(),
            server_db,
            receiver,
            &RwLock::new(()),
            move |operation| {
                let responses = responses.clone();
                async move {
                    let MetadataOperation::Get {
                        source,
                        external_id,
                    } = operation
                    else {
                        unreachable!();
                    };
                    if source == "vndb" {
                        return Ok(json!({
                            "sources": [
                                {"source":"bgm", "external_id":"99", "data":{"name":"关联作品"}},
                                {"source":"vndb", "external_id":external_id,
                                 "data": (external_id == "v4").then(|| json!({"name":"CLANNAD"}))}
                            ]
                        }));
                    }
                    responses
                        .into_iter()
                        .find(|draft| {
                            draft["id_type"] == source
                                && draft["sources"][0]["external_id"] == external_id
                        })
                        .ok_or_else(|| format!("缺少 {source} {external_id} 详情样本"))
                }
            },
            move || {
                count.fetch_add(1, Ordering::SeqCst);
            },
        )
        .await;
    });
    let update = || Request::GameUpdate {
        id: game.id,
        updates: json!({"custom_data":{"name":"CLI 新名称"}}),
    };
    assert!(
        matches!(call(port,"wrong",update()).await, Response::Error {code,..} if code == "unauthorized")
    );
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
    let matched = |external_id: &str| Request::Metadata {
        operation: MetadataOperation::Match {
            game_id: game.id,
            source: "vndb".into(),
            external_id: external_id.into(),
        },
    };
    let result = call(port, "secret", matched("v4")).await;
    assert!(matches!(result, Response::Ok { data } if
        data["id_type"] == "vndb" &&
        data["sources"] == json!([{"source":"vndb","external_id":"v4","data":{"name":"CLANNAD"}}]) &&
        data["custom_data"]["name"] == "CLI 新名称"
    ));
    assert!(matches!(
        call(port, "secret", matched("v9")).await,
        Response::Error { code, .. } if code == "metadata_failed"
    ));
    assert!(matches!(
        call(port, "secret", Request::GameGet { id: game.id }).await,
        Response::Ok { data } if data["sources"][0]["external_id"] == "v4"
    ));
    assert_eq!(changes.load(Ordering::SeqCst), 3);
    // 多源草稿可能带有关联身份。匹配只写入选中的主源，其他来源与本地资料继续保留。
    for expected in details {
        let main = &expected["sources"][0];
        let source = main["source"].as_str().unwrap();
        let external_id = main["external_id"].as_str().unwrap();
        let result = call(
            port,
            "secret",
            Request::Metadata {
                operation: MetadataOperation::Match {
                    game_id: game.id,
                    source: source.into(),
                    external_id: external_id.into(),
                },
            },
        )
        .await;
        let Response::Ok { data } = result else {
            panic!("匹配 {source} 失败")
        };
        let records = data["sources"].as_array().unwrap();
        let selected = records
            .iter()
            .find(|record| record["source"] == source)
            .unwrap();
        assert_eq!(selected["external_id"], external_id);
        assert_eq!(selected["data"]["name"], main["data"]["name"]);
        assert!(
            records
                .iter()
                .any(|record| record["source"] == "vndb" && record["external_id"] == "v4")
        );
        assert_eq!(data["id_type"], source);
        assert_eq!(data["custom_data"]["name"], "CLI 新名称");
    }
    assert_eq!(changes.load(Ordering::SeqCst), 9);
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
            &server_gate,
            |_| async { unreachable!() },
            || {},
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
