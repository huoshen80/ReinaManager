use crate::{
    Endpoint, Envelope, MAX_REQUEST_BYTES, MAX_RESPONSE_BYTES, PROTOCOL_VERSION, Request, Response,
    endpoint_path,
};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

/// 每次调用独立连接，写操作不会自动重试，避免回包丢失后重复应用。
pub fn send_request(request: Request) -> Result<Response, String> {
    let file = std::fs::File::open(endpoint_path()?).map_err(|_| {
        "找不到运行中的 ReinaManager，请先启动主程序；开发版需使用 --dev".to_string()
    })?;
    let endpoint: Endpoint = serde_json::from_reader(file.take(4096))
        .map_err(|_| "CLI 连接信息无效，请重启 ReinaManager".to_string())?;
    if endpoint.version != PROTOCOL_VERSION || endpoint.port == 0 || endpoint.token.len() != 64 {
        return Err(
            "CLI 协议版本不匹配或连接信息无效，请使用同一安装包中的主程序和 reinacli".into(),
        );
    }
    let mut stream = TcpStream::connect_timeout(
        &SocketAddr::from((Ipv4Addr::LOCALHOST, endpoint.port)),
        Duration::from_secs(3),
    )
    .map_err(|_| {
        "无法连接 ReinaManager，请确认主程序已经启动且未进入数据库恢复或退出流程".to_string()
    })?;
    let timeout = Some(Duration::from_secs(30));
    stream
        .set_read_timeout(timeout)
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(timeout)
        .map_err(|e| e.to_string())?;
    let bytes = serde_json::to_vec(&Envelope {
        version: PROTOCOL_VERSION,
        token: endpoint.token,
        request,
    })
    .map_err(|e| e.to_string())?;
    if bytes.len() > MAX_REQUEST_BYTES {
        return Err("请求超过 64 KiB，请缩小修改范围".into());
    }
    stream
        .write_all(&(bytes.len() as u32).to_be_bytes())
        .and_then(|_| stream.write_all(&bytes))
        .map_err(|_| "发送请求失败，操作结果未知，请查询当前数据后再决定是否重试".to_string())?;
    let mut size = [0; 4];
    stream.read_exact(&mut size).map_err(|_| {
        "等待结果失败或超时，操作可能已完成，请查询当前数据，勿直接重试写入".to_string()
    })?;
    let size = u32::from_be_bytes(size) as usize;
    if size == 0 || size > MAX_RESPONSE_BYTES {
        return Err("响应大小无效；写操作结果请通过查询确认".into());
    }
    let mut bytes = vec![0; size];
    stream
        .read_exact(&mut bytes)
        .map_err(|_| "读取结果中断，请查询当前数据确认操作结果".to_string())?;
    serde_json::from_slice(&bytes).map_err(|_| "主程序返回了无效响应，请确认客户端版本一致".into())
}
