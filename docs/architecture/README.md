# 架构总览

ReinaManager 是由 React 前端与 Rust 后端组成的 Tauri 2 桌面应用。

## 系统边界

```mermaid
flowchart LR
    UI["React 页面 / 组件"]
    Hooks["Feature / Query Hooks"]
    Services["前端 Services"]
    Bridge["Tauri IPC / Events"]
    Rust["Rust Commands / Workflows"]
    Repo["Repositories"]
    DB[("SQLite")]
    Native["文件 / 进程 / 系统 API"]
    Remote["外部 API / 下载服务"]

    UI --> Hooks --> Services --> Bridge --> Rust
    Rust --> Repo --> DB
    Rust --> Native
    Services -->|元数据 HTTP| Remote
    Rust -->|OAuth / 下载| Remote
    Rust -. event .-> UI
```

React 负责界面、用例编排、查询缓存和元数据整合；Rust 负责本地持久化、文件系统、游戏进程、安装、备份、OAuth 和桌面集成。SQLite 保存核心业务数据，TanStack Query 缓存查询结果，Zustand 保存 UI 状态和偏好。

本地请求经 `src/services/invoke` 进入 Tauri commands；安装进度、游戏会话和授权结果通过 event 回传。元数据请求经前端 Tauri HTTP 插件发出，OAuth 与安装下载由 Rust 发起。图片协议提供本地封面和远程图片代理，`reinamanager://` 接收安装请求。

独立的 `reinacli` 客户端通过经过鉴权的本机通信调用应用，必要时启动同目录主程序的 headless 模式，在主进程内复用业务服务与数据库连接，不自行打开数据库。CLI 写入通过事件通知前端失效相关查询缓存；调用和构建方式见 [`CLI 指南`](../cli.md)。

图中 repository 是常规数据库入口；安装、备份、OAuth 和游戏启动工作流也会直接访问 SeaORM entity。

## 目录地图

```text
src/
├── pages/              路由页面与页面私有逻辑
├── components/         跨页面 UI 组件
├── hooks/queries/      Query key、query、mutation、缓存策略
├── hooks/features/     用例级编排
├── services/invoke/    Tauri IPC 边界
├── services/           文件、运行时、认证、云端等工作流
├── metadata/           候选展示、用户选源与资料更新策略
├── store/              Zustand 客户端状态
└── providers/          Router、Query、i18n 和主题

src-tauri/
├── src/                Tauri/Rust 应用代码
├── migration/          SeaORM 顺序迁移 crate
├── reina-path/         运行环境与标准/便携模式路径
├── reina-download/     可暂停、恢复的下载引擎
├── reina-metadata/     主程序与离线 CLI 共用的资料组合规则
├── reinacli/           独立命令行客户端与本机通信契约
└── capabilities/       Tauri 权限声明
```

## 启动边界

后端入口 [`src-tauri/src/lib.rs`](../../src-tauri/src/lib.rs) 在访问数据前固定运行环境，并组装插件与 commands；[`lifecycle.rs`](../../src-tauri/src/lifecycle.rs) 负责启动和退出编排，打开数据库前先恢复上次中断的换库操作。完成数据库迁移后处理历史封面，再注册业务数据库连接、恢复可用任务、启动 CLI 服务并按需创建主窗口。数据库连接或结构迁移失败时，通过原生提示告知用户，确认后退出；封面迁移失败不阻止启动，详细错误写入日志，普通启动在窗口创建后汇总提示一次，静默启动不展示封面警告。开发与正式环境的数据隔离由 `reina-path` 统一管理。

前端入口 [`src/main.tsx`](../../src/main.tsx) 在挂载前完成首屏所需的状态和资源路径初始化；托盘、游戏会话监听和自动备份由应用级逻辑初始化，不依赖具体页面。

`--headless` 复用后端初始化但不创建 WebView，启动失败记录日志并退出。普通启动请求通过单实例入口交给原进程，在初始化就绪后串行创建或显示主窗口；后台唤醒请求不触发界面。依赖前端编排的功能在窗口加载后才启用。

## 继续阅读

- React 分层和状态边界：[`frontend.md`](frontend.md)
- Rust 模块和存储：[`backend.md`](backend.md)
- 游戏库缓存与索引：[`game-library.md`](game-library.md)
- 外部元数据适配：[`metadata.md`](metadata.md)
