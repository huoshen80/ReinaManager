use clap::{Parser, Subcommand};
use reinacli::{MAX_REQUEST_BYTES, Request};
use std::io::Read;
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "reinacli",
    version,
    about = "ReinaManager 本地命令行客户端（主程序需要保持运行，结果以 JSON 输出）"
)]
pub struct Arguments {
    /// 连接开发版，默认连接正式版（含便携版）。
    #[arg(long, global = true)]
    pub dev: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// 检查主程序连接和协议版本。
    Ping,
    /// 查询和修改本地游戏（不执行远端元数据搜索）。
    Games {
        #[command(subcommand)]
        command: Games,
    },
    /// 管理真实分组和分类。
    Collections {
        #[command(subcommand)]
        command: Collections,
    },
}

#[derive(Subcommand)]
enum Games {
    /// 按名称或别名查询，固定按游戏 ID 升序分页。
    List {
        #[arg(long)]
        query: Option<String>,
        #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u32).range(1..=100))]
        limit: u32,
        #[arg(long, default_value_t = 0, value_parser = clap::value_parser!(u32).range(0..=1_000_000))]
        offset: u32,
    },
    /// 读取游戏原始详情，包含本地路径，请勿公开输出。
    Get {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
    },
    /// 应用 JSON 文件中的局部更新。允许 custom_data、clear、localpath、executable。
    Update {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
        #[arg(long)]
        file: PathBuf,
    },
}

#[derive(Subcommand)]
enum Collections {
    /// 不传 parent-id 列出分组，传入分组 ID 列出其分类。
    List {
        #[arg(long, value_parser = clap::value_parser!(i32).range(1..))]
        parent_id: Option<i32>,
    },
    /// 创建分组；传 parent-id 则在该分组中创建分类。
    Create {
        name: String,
        #[arg(long, value_parser = clap::value_parser!(i32).range(1..))]
        parent_id: Option<i32>,
    },
    /// 重命名分组或分类。
    Rename {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
        name: String,
    },
    /// 列出分类中的游戏 ID。
    Games {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
    },
    /// 将游戏加入分类。
    Add {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
        #[arg(required = true, num_args = 1.., value_parser = clap::value_parser!(i32).range(1..))]
        game_ids: Vec<i32>,
    },
    /// 将游戏移出分类，不删除游戏。
    Remove {
        #[arg(value_parser = clap::value_parser!(i32).range(1..))]
        id: i32,
        #[arg(required = true, num_args = 1.., value_parser = clap::value_parser!(i32).range(1..))]
        game_ids: Vec<i32>,
    },
}

impl Arguments {
    pub fn request(self) -> Result<Request, String> {
        Ok(match self.command {
            Command::Ping => Request::Ping,
            Command::Games { command } => match command {
                Games::List {
                    query,
                    limit,
                    offset,
                } => Request::GamesList {
                    query,
                    limit,
                    offset,
                },
                Games::Get { id } => Request::GameGet { id },
                Games::Update { id, file } => {
                    let file =
                        std::fs::File::open(file).map_err(|e| format!("无法打开更新文件: {e}"))?;
                    let mut bytes = Vec::new();
                    file.take((MAX_REQUEST_BYTES + 1) as u64)
                        .read_to_end(&mut bytes)
                        .map_err(|e| format!("无法读取更新文件: {e}"))?;
                    if bytes.len() > MAX_REQUEST_BYTES {
                        return Err("更新文件超过 64 KiB".into());
                    }
                    let updates = serde_json::from_slice(&bytes)
                        .map_err(|e| format!("更新文件不是有效 JSON: {e}"))?;
                    Request::GameUpdate { id, updates }
                }
            },
            Command::Collections { command } => match command {
                Collections::List { parent_id } => Request::CollectionsList { parent_id },
                Collections::Create { name, parent_id } => {
                    Request::CollectionCreate { name, parent_id }
                }
                Collections::Rename { id, name } => Request::CollectionRename { id, name },
                Collections::Games { id } => Request::CollectionGames { id },
                Collections::Add { id, game_ids } => Request::CollectionAdd { id, game_ids },
                Collections::Remove { id, game_ids } => Request::CollectionRemove { id, game_ids },
            },
        })
    }
}
