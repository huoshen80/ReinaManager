use reinacli::{
    Endpoint, Envelope, MAX_REQUEST_BYTES, MAX_RESPONSE_BYTES, PROTOCOL_VERSION, Request, Response,
    endpoint_path,
};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::process::{Command, Stdio};
use std::time::Duration;

fn connect() -> Result<Option<(TcpStream, Endpoint)>, String> {
    let file = match std::fs::File::open(endpoint_path()?) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let endpoint: Endpoint = serde_json::from_reader(file.take(4096))
        .map_err(|_| "CLI 连接信息无效，请重启 ReinaManager".to_string())?;
    if endpoint.version != PROTOCOL_VERSION || endpoint.port == 0 || endpoint.token.len() != 64 {
        return Err("CLI 协议版本不匹配或连接信息无效，请使用配套客户端".into());
    }
    let stream = match TcpStream::connect_timeout(
        &SocketAddr::from((Ipv4Addr::LOCALHOST, endpoint.port)),
        Duration::from_millis(500),
    ) {
        Ok(stream) => stream,
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    Ok(Some((stream, endpoint)))
}

fn connect_or_start() -> Result<(TcpStream, Endpoint), String> {
    if let Some(connection) = connect()? {
        return Ok(connection);
    }
    let executable = std::env::current_exe().map_err(|e| e.to_string())?;
    let parent = executable.parent().ok_or("无法确定客户端所在目录")?;
    let main = parent.join(if cfg!(windows) {
        "ReinaManager.exe"
    } else {
        "ReinaManager"
    });
    if !main.is_file() {
        return Err("找不到同目录的 ReinaManager 主程序，请保留配套文件或先手动启动主程序".into());
    }
    let mut command = Command::new(main);
    command
        .arg("--headless")
        .arg(if reina_path::runtime_environment().is_development() {
            "--cli-dev"
        } else {
            "--cli-production"
        })
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    configure_headless_command(&mut command).map_err(|e| format!("无法禁用标准句柄继承: {e}"))?;
    start_host(|| command.spawn(), connect)
}

#[cfg(windows)]
fn configure_headless_command(command: &mut Command) -> std::io::Result<()> {
    use std::io::{stderr, stdin, stdout};
    use std::os::windows::io::AsRawHandle;
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::Foundation::{
        HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, SetHandleInformation,
    };

    // Stdio::null 不阻止后台继承原管道，调用方会一直等不到 EOF。
    // CommandExt::inherit_handles 稳定后可改用 inherit_handles(false)。
    for handle in [
        stdin().as_raw_handle(),
        stdout().as_raw_handle(),
        stderr().as_raw_handle(),
    ] {
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            continue;
        }
        // 只清除当前进程标准句柄的继承位，句柄仍由标准库管理。
        if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    command.creation_flags(0x08000000); // CREATE_NO_WINDOW：后台唤醒不弹出控制台。
    Ok(())
}

fn start_host(
    mut launch: impl FnMut() -> std::io::Result<std::process::Child>,
    mut connect: impl FnMut() -> Result<Option<(TcpStream, Endpoint)>, String>,
) -> Result<(TcpStream, Endpoint), String> {
    let mut spawn = || launch().map_err(|e| format!("启动 ReinaManager 后台失败: {e}"));
    let mut child = spawn()?;
    let mut retried = false;
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(connection) = connect()? {
            // 后台是常驻进程，回收句柄由独立线程负责，不阻塞本次命令。
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            return Ok(connection);
        }
        if std::time::Instant::now() >= deadline {
            return Err(
                "等待 ReinaManager 后台就绪超时，请检查主程序日志；后台可能仍在迁移数据".into(),
            );
        }
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            if !status.success() {
                return Err(format!(
                    "ReinaManager 后台启动失败（{status}），请检查配套版本、--dev 选项和主程序日志"
                ));
            }
            // 旧实例可能已删除连接文件但仍持有单实例锁。先等其他实例就绪，只补启动一次。
            if !retried {
                std::thread::sleep(Duration::from_millis(300));
                if let Some(connection) = connect()? {
                    return Ok(connection);
                }
                if std::time::Instant::now() < deadline {
                    child = spawn()?;
                    retried = true;
                }
                continue;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// 每次调用独立连接，写操作不会自动重试，避免回包丢失后重复应用。
pub fn send_request(request: Request) -> Result<Response, String> {
    let waits_for_exit = matches!(request, Request::AppQuit | Request::DatabaseRestore { .. });
    let (mut stream, endpoint) = if matches!(request, Request::AppStatus | Request::AppQuit) {
        let Some(connection) = connect()? else {
            return Ok(Response::Ok {
                data: serde_json::json!({
                    "running": false, "gui": false, "visible": false, "headless": false,
                    "game_busy": false, "install_busy": false
                }),
            });
        };
        connection
    } else {
        connect_or_start()?
    };
    let timeout = Some(Duration::from_secs(
        if matches!(
            request,
            Request::DatabaseBackup | Request::DatabaseRestore { .. } | Request::AppQuit
        ) {
            1800
        } else if matches!(
            request,
            Request::Scan { .. }
                | Request::Steam { .. }
                | Request::Metadata { .. }
                | Request::GameLaunch { .. }
        ) {
            180
        } else {
            30
        },
    ));
    stream
        .set_read_timeout(timeout)
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(timeout)
        .map_err(|e| e.to_string())?;
    let bytes = serde_json::to_vec(&Envelope {
        version: PROTOCOL_VERSION,
        token: endpoint.token.clone(),
        request,
    })
    .map_err(|e| e.to_string())?;
    if bytes.len() > MAX_REQUEST_BYTES {
        return Err("请求超过 8 MiB，请缩小修改范围".into());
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
    let response: Response =
        serde_json::from_slice(&bytes).map_err(|_| "主程序返回了无效响应，请确认客户端版本一致")?;
    if waits_for_exit && matches!(response, Response::Ok { .. }) {
        // 退出响应先于服务端清理连接文件，避免下一条还原命令误连旧实例。
        let path = endpoint_path()?;
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            match std::fs::File::open(&path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                Ok(ref file)
                    if serde_json::from_reader::<_, Endpoint>(file.take(4096))
                        .is_ok_and(|current| current.token != endpoint.token) =>
                {
                    break;
                }
                _ => {}
            }
            if std::time::Instant::now() >= deadline {
                return Err(
                    "操作已成功，旧实例尚未清理连接信息，请用 app status 确认状态，勿重复操作"
                        .into(),
                );
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn headless_start_does_not_leave_agent_pipes_inheritable() {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::{GetHandleInformation, HANDLE_FLAG_INHERIT};

        // 用独立进程接收真实管道，避免改动并行测试的标准句柄。
        let mut command = Command::new(std::env::current_exe().unwrap());
        if std::env::var_os("REINACLI_PIPE_TEST").is_none() {
            let output = command
                .args(["--exact", std::thread::current().name().unwrap()])
                .env("REINACLI_PIPE_TEST", "1")
                .stdin(Stdio::piped())
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            return;
        }
        let handles = [
            std::io::stdin().as_raw_handle(),
            std::io::stdout().as_raw_handle(),
            std::io::stderr().as_raw_handle(),
        ];
        let inheritable = |handle| {
            let mut flags = 0;
            assert_ne!(unsafe { GetHandleInformation(handle, &mut flags) }, 0);
            flags & HANDLE_FLAG_INHERIT != 0
        };
        assert!(handles.into_iter().all(inheritable));
        configure_headless_command(&mut command).unwrap();
        assert!(!handles.into_iter().any(inheritable));
    }

    #[test]
    fn startup_retries_once_when_the_first_host_exits_cleanly() {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command.arg("--list").stdout(Stdio::null());
        let mut launches = 0;
        let mut checks = 0;
        let result = start_host(
            || {
                launches += 1;
                let mut child = command.spawn()?;
                assert!(child.wait()?.success());
                Ok(child)
            },
            || {
                checks += 1;
                if checks == 5 {
                    Err("停止轮询".into())
                } else {
                    Ok(None)
                }
            },
        );
        assert_eq!(launches, 2);
        assert!(matches!(result, Err(message) if message == "停止轮询"));
    }
}
