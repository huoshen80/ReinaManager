# reinacli

`reinacli` 是随 ReinaManager 提供的独立命令行客户端，由终端、脚本或本地 Agent 调用。连接不到主程序时，客户端会启动同目录主程序的 `--headless` 模式并等待就绪；数据库始终由主进程管理。

## 后台与界面启动

`ReinaManager --headless` 只初始化后端业务与 CLI 服务，不创建 WebView 或加载 React。它与隐藏窗口的静默启动不同；前端承担的元数据匹配、托盘和自动备份调度不会在此模式运行。

后台常驻后，用户正常打开 ReinaManager 时，单实例机制会让原进程创建并显示主窗口，复用已有数据库连接；再次执行 CLI 或启动 `--headless` 不会弹出界面。需要结束后台时，可以正常打开界面后使用应用退出功能。

客户端只在发送业务请求之前尝试启动后台。请求发出后发生断连或超时不会自动重试写入。等待启动超时也不会强制结束可能仍在执行数据迁移的后台。

## 调用

Windows 安装版与便携版的 `reinacli.exe` 位于主程序同级。可以使用绝对路径调用，或自行将所在目录加入 PATH。便携版应保留与主程序配套的客户端，不单独移动 EXE。

```powershell
.\reinacli.exe --help
.\reinacli.exe ping
.\reinacli.exe games list --query "游戏名" --limit 20
.\reinacli.exe games get 123
```

以下示例省略路径和 Windows 的 `.exe` 后缀。游戏、分组和分类均使用查询结果中的真实 ID，不使用名称或列表序号作为 ID。游戏列表按 ID 升序分页，`--offset` 用于继续读取。

## 修改游戏

第一版支持修改本地自定义信息、游玩状态和启动位置，不执行远端元数据搜索、自动识别或来源快照替换。修改前先读取游戏详情，核对目标。

将局部修改保存为 UTF-8 JSON 文件，例如 `changes.json`：

```json
{
  "custom_data": {
    "name": "修正后的名称",
    "tags": ["待整理", "视觉小说"]
  }
}
```

```text
reinacli games update 123 --file changes.json
```

`custom_data` 按字段更新，未提供的字段保留；将其中某个字段设为 `null` 会移除该字段的自定义覆盖。数组字段按整组替换。未知字段和空修改会被拒绝，其他允许字段以 `games update --help` 和应用侧校验为准。写入成功后，主程序通知界面刷新相关缓存。

游玩状态字段 `clear` 沿用项目定义：`1` 想玩、`2` 玩过、`3` 在玩、`4` 搁置、`5` 弃坑。

## 整理收藏夹

不传 `--parent-id` 时查询或创建根分组；传入分组 ID 时查询或创建其分类。只有分类可以增减游戏成员。

```text
reinacli collections list
reinacli collections create "我的收藏"
reinacli collections list --parent-id 8
reinacli collections create "待玩" --parent-id 8
reinacli collections rename 9 "近期想玩"
reinacli collections games 9
reinacli collections add 9 123 456
reinacli collections remove 9 123
```

`remove` 只移除分类成员，不删除游戏。分类列表不包含前端派生的开发商分类。

## Agent 和脚本

- 成功结果以 JSON 写入 stdout，退出码为 `0`。
- 执行、连接或文件输入失败时，错误 JSON 写入 stderr，退出码为 `1`。
- 参数用法错误由帮助系统说明，退出码为 `2`；`--help`、`--version` 无需主程序运行。
- 先查询、核对 ID，再提交局部修改。不要把连接失败当作空游戏库，也不要对结果不明的写操作自动重试。
- `games get` 包含本地路径等原始游戏资料，处理输出时应遵循用户授权范围。

目前不提供任意 SQL、删除游戏、启动游戏、备份或远端元数据识别命令。

## 开发与构建

CLI 默认连接正式版，含便携版。开发版使用单独的连接信息，必须显式添加 `--dev`，不会回退连接正式版。自动启动时会核对主程序构建环境，防止错配文件打开另一份数据库；客户端旁边没有主程序时，需先构建并启动对应主程序。

```text
cargo run --manifest-path src-tauri/Cargo.toml -p reinacli -- --dev ping
pnpm build:cli --debug
pnpm tauri dev
pnpm tauri build
```

`pnpm build:cli` 构建发行客户端；`--debug` 构建开发客户端。构建模式只改变优化配置，连接哪个应用仍由运行参数 `--dev` 决定。

Tauri 开发和发行钩子会先构建客户端，再将其作为 external binary 随应用打包；Windows 便携包也包含客户端。单独用 Cargo 检查或构建主程序前，需要先运行 `pnpm build:cli --debug`，为当前目标准备该文件。交叉构建由 Tauri 传递目标和构建模式，脚本位于 [`scripts/build-cli.mjs`](../scripts/build-cli.mjs)。

## 实现边界

客户端与应用通过本机连接通信，连接凭据每次启动重新生成。开发与正式环境隔离；同一用户的安装版和便携版通过相同正式环境发现位置连接当前主进程。不要公开、复制或手动修改连接凭据。数据库关闭或导入替换前，主进程停止 CLI 服务。

命令定义与通信契约见 [`reinacli`](../src-tauri/reinacli)，应用侧入口见 [`cli`](../src-tauri/src/cli.rs)。共用业务服务的约束见 [后端架构](architecture/backend.md)。
