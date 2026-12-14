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
.\reinacli.exe games list --json
.\reinacli.exe games get 123
```

默认输出适合终端阅读的列表、分层详情或操作摘要。全局参数 `--json` 可放在子命令前后，输出完整 JSON 结果，适合 Agent 和脚本。游戏、分组和分类均使用查询结果中的真实 ID，不使用名称或列表序号作为 ID。游戏列表默认按 ID 升序分页，`--offset` 用于继续读取。以下示例省略路径和 Windows 的 `.exe` 后缀。

游戏列表默认每页 20 条，分页时 `--limit` 最多为 100。使用 `games list --all` 或 `games list --limit 0` 输出全部匹配游戏，可与 `--query`、`--json` 组合；全部输出时不能指定非零 offset，`--all` 不与显式分页参数混用。单次响应仍受通信大小限制，超出时应使用分页。

普通列表用符号展示状态：`✓` 玩过、`▶` 在玩、`○` 搁置、`✗` 弃坑。想玩和未标记不显示符号；JSON 中的原始 `clear` 数值保持不变。

### 筛选和查询排序

`--status` 可重复传入，多个状态取 OR；`--tag` 可重复传入，多个标签取 AND，标签按去除首尾空白、忽略大小写的完整名称匹配。不同维度同时满足，先筛选排序再分页。

```text
reinacli games list --status playing --status played --tag "剧情" --tag "悬疑"
reinacli games list --collection 9 --sort manual
reinacli games list --group 8 --type local --sort lastplayed --order desc
reinacli games list --nsfw false --all --json
```

`--query` 匹配自定义名称、别名以及各绑定来源的名称和多语言标题。标签与 NSFW 筛选只使用当前展示模式合并后的数据。

状态名称为 `wish`、`played`、`playing`、`on-hold`、`dropped`。分类和根分组分别用 `--collection`、`--group` 指定，不混用。游戏类型及普通排序字段沿用游戏库能力，完整选项见 `games list --help`；`manual` 只适用于指定分类。查询排序不修改已保存顺序，CLI 不读取前端界面的当前筛选状态或名称展示偏好。

## 修改游戏

游戏新增、更新和删除复用 GUI 的 service；不会联网搜索或识别元数据。修改前先读取游戏详情，核对目标。更新 JSON 可提交现有游戏 DTO 的配置、来源变更和自定义资料，封面替换仍经过统一资产处理流程。

```text
reinacli games create --file game.json
reinacli games import --file games.json
reinacli games delete 123 456
```

新增文件为游戏对象，批量新增文件为对象数组；最小自定义游戏可写为 `{"custom_data":{"name":"游戏名"}}`，默认新增为想玩。提供来源快照时使用已有新增 DTO 的 `sources`，来源更新使用更新 DTO 的 `upsert_sources` / `remove_sources`；来源数据必须为对象或空值，共享展示字段检查类型，私有字段继续保留。批量新增保留 service 逐项执行语义，存在失败时返回完整结果和非零退出码，不能盲目重试整个批次。`delete` 删除库内记录、关联资料和封面，不删除游戏安装目录。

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
reinacli collections list --parent-id 8 --sort game_count --order desc
reinacli collections create "待玩" --parent-id 8
reinacli collections rename 9 "近期想玩"
reinacli collections games 9
reinacli collections add 9 123 456
reinacli collections remove 9 123
reinacli collections get 9
reinacli collections update 9 --file collection.json
reinacli collections move 9 --parent-id 12
reinacli collections set-games 9 123 456
reinacli collections reorder 9 456 123
reinacli games collections 123
reinacli games set-collections 123 9 10
reinacli collections delete 9
```

`remove` 只移除分类成员，不删除游戏。分类列表不包含前端派生的开发商分类。`collections delete` 会级联删除下属分类和成员关联，游戏记录继续保留。

收藏更新文件是字段补丁，例如 `{"name":"近期想玩"}`；`icon:null` 清除图标，不允许通过 CLI 修改分组或分类的 `sort_order`。分类可通过 `move` 或补丁中的 `parent_id` 移动到另一个根分组，不允许创建第三层或将根分组降级。移动保持分类 ID、游戏成员和分类内游戏顺序；GUI 同步 CLI 变动时，打开中的分类会跟随新的父分组，分类或分组被删除时退回仍存在的上级。查询失败保留当前导航，不将错误当作删除；等待查询期间用户已切换位置时，不覆盖用户的新选择。

分组和分类查询默认沿用保存的顺序；也可用 `--sort` 指定 service 已有的时间或游戏数量排序，并用 `--order` 指定方向。这只改变本次输出，不保存顺序。

`set-games` 完整替换分类成员，`games set-collections` 完整替换游戏所属分类；省略 ID 列表表示清空。`reorder` 必须提供分类中全部游戏 ID，且无重复，仓储在事务内校验成员集合；它只改变顺序，不增删成员。全量替换前应重新查询，避免依据旧列表覆盖其他入口刚做的修改。

## 游玩统计

```text
reinacli stats summary
reinacli stats game 123
reinacli stats sessions 123 --limit 20 --offset 0
reinacli stats recent
reinacli stats distribution --start-date 2026-01-01 --end-date 2026-01-31 --game-id 123
reinacli stats add-session 123 --start-time 1735732800 --duration 42
reinacli stats delete-session 456
```

时长用分钟，开始时间用 Unix 秒。最近会话和单游戏会话支持分页。分布按会话开始时的本地小时和星期汇总，星期从周日开始，包含起止两日。可重复传入 `--game-id`，省略时统计全库。删除需要会话 ID，补录和删除会在事务中更新统计。

## 只读工具

```text
reinacli games bindings vndb
reinacli scan "D:\Games" --max-depth 3
reinacli scan . --scan-mode first_level_directory --scan-executables
reinacli steam --exclude-existing
reinacli savedata 123
```

来源绑定返回本地游戏 ID 与来源作品 ID。目录扫描默认按可执行文件发现未入库游戏，相对路径按终端的当前目录解析。Steam 扫描可排除已入库游戏。存档命令只列出备份记录和数量。扫描不会自动导入或启动游戏。

## Agent 和脚本

`reinacli guide` 在本地输出英文操作指南，也支持 `--json`。CLI 修改仅写入本地库，不触发云端状态或评价同步。


- Agent 和脚本应显式传入 `--json`；默认展示内容不作为解析契约。既有 JSON 调用需要补充此参数。
- 成功结果写入 stdout，退出码为 `0`；`--json` 保留完整业务数据结构。
- 执行、连接或文件输入失败时，错误写入 stderr，退出码为 `1`；`--json` 返回包含 `status`、`code` 和 `message` 的错误对象。
- 参数用法错误退出码为 `2`，传入 `--json` 时同样输出错误 JSON。`--help`、`--version` 始终输出普通帮助文本，无需主程序运行。
- 先查询、核对 ID，再提交局部修改。不要把连接失败当作空游戏库，也不要对结果不明的写操作自动重试。
- `games get` 包含本地路径等原始游戏资料，处理输出时应遵循用户授权范围。

目前不提供任意 SQL、启动游戏、备份或远端元数据识别命令。

## 开发与构建

日常开发无需预先手动构建。第一个终端运行 `pnpm dev:headless`，Tauri 会自动准备 CLI、启动 Vite 并以 headless 模式启动开发主程序；修改 Rust 时自动重新编译，前端保留热更新。不要另开 `pnpm dev` 或第二个 Tauri dev，以免重复占用端口。

第二个终端通过 Cargo 直接运行开发 CLI，增量编译由 Cargo 处理：

```powershell
pnpm dev:cli ping
pnpm dev:cli games list
pnpm dev:cli games list --json
```

验证同一后台启用 GUI 时，执行 `Start-Process .\src-tauri\target\debug\ReinaManager.exe`，Vite 已由第一个终端提供。结束后在第一个终端按 Ctrl+C 停止开发会话。

CLI 默认连接正式版，含便携版。开发版使用单独的连接信息，必须显式添加 `--dev`，不会回退连接正式版。自动启动时会核对主程序构建环境，防止错配文件打开另一份数据库；客户端旁边没有主程序时，需先构建并启动对应主程序。

修改后端后需让 Tauri dev 完成重新编译并重启后台，才能使用新增命令；单独的 `dev:cli` 只编译客户端，不更新或替换已运行的主程序。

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
