# reinacli

`reinacli` 是随 ReinaManager 提供的独立命令行客户端，由终端、脚本或本地 Agent 调用。连接不到主程序时，客户端会启动同目录主程序的 `--headless` 模式并等待就绪；数据库始终由主进程管理。

## 后台与界面启动

`ReinaManager --headless` 只初始化后端业务与 CLI 服务，不创建 WebView 或加载 React。它与隐藏窗口的静默启动不同；在线元数据查询和指定来源匹配可用，托盘和自动备份调度不会在此模式运行。

后台常驻后，用户正常打开 ReinaManager 时，单实例机制会让原进程创建并显示主窗口，复用已有数据库连接；再次执行 CLI 或启动 `--headless` 不会弹出界面。

`reinacli app status --json` 和 `reinacli app quit` 只连接当前环境的已有实例，不会唤醒主程序。没有可连接的实例时返回 `running: false`，重复退出也可安全执行。连接信息损坏或协议不一致时会报错。

- `gui` 表示主窗口存在，`visible` 表示窗口可见。隐藏到托盘时前者为真、后者为假。纯后台运行时 `headless` 为真。
- `game_busy` 和 `install_busy` 表示有游戏正在启动或监控、有安装任务正在执行。任一为真时拒绝退出。
- `app quit` 退出整个实例。GUI 会执行正常的窗口状态保存和按偏好配置的退出备份。还原前若有 GUI，先正常退出，成功后再调用 `database restore`。不要用会自动唤醒后台的 `ping` 确认退出。

服务端并发接收请求，写入按完整请求入队顺序串行处理。运行状态查询不等待数据库写入。队列持续满载时返回 `server_busy`，该请求尚未执行。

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

游戏列表默认每页 20 条，分页时 `--limit` 最多为 100。使用 `games list --all` 或 `games list --limit 0` 输出全部匹配游戏，可与 `--query`、`--json` 组合；全部输出时不能指定非零 offset，`--all` 不与显式分页参数混用。

16 MiB 限制仅适用于文件输入和封装后的请求。响应可以超过 16 MiB，单帧长度仍由 4 字节无符号整数表示。单条新增和更新返回完整游戏资料，批量导入只返回统计、成功 ID 和逐项错误。大数据量查询建议分页，以降低内存占用。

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

状态名称为 `wish`、`played`、`playing`、`on-hold`、`dropped`。分类和根分组分别用 `--collection`、`--group` 指定，不混用。游戏类型及普通排序字段沿用游戏库能力，完整选项见 `games list --help`；`manual` 只适用于指定分类。查询排序不修改已保存顺序，CLI 独立筛选，名称展示与排序沿用本机共享的来源顺序、原名偏好及设备语言。

## 搜索和匹配在线元数据

```text
reinacli search "CLANNAD" --source vndb --limit 5
reinacli search "CLANNAD" --json
reinacli search --source vndb --id v4 --json
reinacli metadata get --source vndb --id v4 --json > draft.json
reinacli games update 123 --file draft.json
reinacli search "CLANNAD" --sources bgm,vndb --spoiler-level 0 --json
reinacli metadata get --source dlsite --id RJ123456 --language ja-JP
reinacli metadata get --pick bgm:13 --pick vndb:v4 --json > details.json
reinacli metadata get --source kun --id 86 --expand --json > expanded.json
```

名称搜索默认使用应用设置中启用的 Mixed 来源，按来源返回候选及其作品 ID。指定单一来源时即使关键词为数字也按名称搜索。Mixed 查询有部分失败时会返回已取得的候选及失败来源。来源名称沿用应用的元数据来源键，账号与代理设置也沿用应用配置。

顶层 `search` 按名称返回候选，带 `--source` 和 `--id` 时预览指定作品详情。两个入口分别复用 `metadata search` 和 `metadata get`，都走只读查询。

两个搜索命令都支持 `--steam-app-id`，例如 `reinacli search "STEINS;GATE" --steam-app-id 412830 --sources hikarinagi,kun --json`。Hikarinagi 和 Kungal 优先按商店 AppID 查询，未命中时按名称搜索，其他来源只用名称。必须提供名称，不能同时指定 `--id`。`--limit` 仅限制名称结果。候选的 `steam_match` 为 `exact` 时表示唯一命中，为 `candidate` 时即使只剩一项也需核对版本，名称结果不含此字段。

确认作品和版本后，按每个候选的来源决定是否补详情，Mixed 搜索也适用。

- `bgm`、`vndb` 候选完整时可跳过详情请求。保存原始搜索 JSON 后，用 `reinacli metadata compose --file hits.json --pick bgm:13 --pick vndb:v4 --json` 离线生成新增对象。可重复传入 `--file` 组合详情草稿，按来源和 ID 选取主记录。更新时加 `--update` 保留展示模式，需要切换至多源展示再加 `--mixed`。组合命令不查库、不联网，写入前仍需确认版本和绑定。
- `hikarinagi`、`ymgal`、`kun`、`dlsite`、`erogamescape` 选定后按 ID 补一次详情。BGM 或 VNDB 候选缺少所需字段时也走这一步。更新会替换该来源的资料，写入前应确认内容完整。

`metadata get` 可重复传入 `--pick 来源:ID` 并行查询指定作品，每个来源仅允许一个 ID。单源 `--source` 和 `--id` 查询可加 `--expand`，仅本次尝试补全已启用 Mixed 来源的一跳关联。两种模式均返回 `data.sources` 和 `failed_sources`，将完整响应传给 `metadata compose` 选择要写入的来源。只有 ID 的记录不能当作完整资料写入。标签归属信息仅供组合时清洗，不会入库。

`games update` 可直接读取未加 `--expand` 的单源详情查询输出的 UTF-8 JSON 草稿，`--file -` 从标准输入读取。输入与封装后的请求均受 16 MiB 上限约束。写入时仅更新草稿主来源并切换到该来源展示，忽略仅含 ID 的关联来源，保留其他来源、自定义字段和本地路径。不会再次请求元数据。多源写入仍使用显式的 `upsert_sources` 补丁。

按名称执行 `search` 或 `metadata search` 时，可以用 `--sources bgm,vndb` 临时选择 2 至 4 个不同来源，不能与 `--source` 同用。单源查询用 `--source`。

搜索和详情预览都支持 `--language`（zh-CN、zh-TW、en-US、ja-JP）和 `--spoiler-level`（0 至 2），具体效果取决于来源。未指定的选项沿用应用偏好。覆盖只对本次刮削有效，不修改设置。

旧版仅保存在 WebView 中的设置需打开一次 GUI 才能迁移。迁移完成前，后台优先采用已有的有效原生设置，缺失时使用内存默认值。没有已保存的语言时，后台使用简体中文，GUI 首启会检测系统语言。CLI 不保存这些默认偏好，但 Store 在进程正常退出时仍可能写入设置文件。后台仍由 ReinaManager 的 Tauri 进程托管，运行环境要求与该进程一致。


### 根据已有作品 ID 反查来源

```powershell
reinacli metadata lookup --source bgm --id 3154 --json
reinacli metadata lookup --source vndb --id v2002 --json
```

`lookup` 接受 Bangumi 条目 ID 或带 v 前缀的 VNDB 作品 ID，直接查询 Hikarinagi 和 Kungal，不受 Mixed 来源选择限制。它只读编号，不按名称回退，不递归扩展，不写入游戏库。Hikarinagi 需要登录，Kungal 支持匿名查询。

`matches` 按来源返回去重后的作品 ID 数组，空数组表示未命中。查询失败的来源只列在 `failed_sources` 中。全部失败时命令以非零状态退出。多个候选可能对应不同版本，不能直接取第一条。

从 `games get` 取得已有 ID 后可先反查，再用 `metadata get` 获取候选详情核对版本。若还需要其他关联来源，可对确认的单个作品使用 `--expand`。核对 `games bindings` 后，用 `metadata compose --update` 只选取缺失来源，再通过 `games update` 应用补丁。反查结果本身不能直接写入。

### Agent 元数据工作流

操作已有游戏前，用 `games get <游戏ID> --json` 读取原始 `sources`，并用 `games bindings <来源> --json` 查重。同一来源已绑定不同 ID、目标 ID 属于另一款游戏或作品版本不明确时，跳过并报告。耗时查询结束后，写入前再核对一次。

| 目标 | 获取资料 | 写入方式 |
| --- | --- | --- |
| 补全关联来源 | 获取 Kun 或 Hikarinagi 详情，找出 `data: null` 的关联 ID。仅对缺少完整资料的来源按 ID 补查一层 | 仅向 `upsert_sources` 添加成功补全的记录，保留已有完整资料和展示模式 |
| 组合 Mixed 资料 | 按来源确认候选，复用可用候选或补详情。每份草稿只取与 `id_type` 一致的完整主记录 | 确认至少两个完整来源后，新增用 `sources`，更新用 `upsert_sources`，指定 `"id_type": "mixed"` |
| 刷新已有资料 | 按原绑定的来源和 ID 获取详情，核对返回身份 | 只提交成功的 `upsert_sources`，省略 `id_type`，避免切换展示来源 |

CLI 不自动追查关联。详情只返回 Mixed 已启用的关联来源，未返回关联不代表原绑定失效。每个来源只保留一条完整记录，失败项不清空、不删除。将同一游戏的变更合成一次 `games update`，没有有效变更则跳过。写入后核对来源 ID 和展示模式。

## 运行游戏和备份游戏库

```text
reinacli games launch 123
reinacli games running --json
reinacli games stop 123
reinacli database backup --json
reinacli database restore "D:\Backups\reina.7z" --confirm
```

启动使用库内配置，默认按活跃时间计时，指定 `--elapsed` 则按启动至退出的时间结算。运行列表只包含本实例监控的游戏，返回本地 ID、开始时间戳、累计活跃秒数和计时模式。停止会终止游戏进程，未保存进度可能丢失。会话结算后才从列表移除。纯后台运行时不会执行前端的游戏退出存档自动备份。

手动备份返回数据库与自定义封面的 7z 包路径，不包含游戏存档。还原前退出 GUI，确保没有运行中的游戏和安装任务。还原必须显式传入 `--confirm`，保护备份失败时中止。7z 替换数据库和自定义封面，db 仅替换数据库。成功后后台退出，下次命令重新唤醒。

若返回 `manual_recovery_required`，自动回滚未完成。后台保留恢复提示，仅接受 `app status` 和 `app quit`。先记录旧数据库、旧自定义封面和保护备份的位置，再用 `app quit` 退出并手动恢复。提示只保留到退出为止。恢复完成前不要启动主程序、重新导入或执行会唤醒后台的命令。

### 已知问题

- 删除游戏前请用 `games running` 确认游戏已结束并完成结算。删除运行中的记录可能导致本次计时和退出存档备份失败。
- 新版 GUI 迁移共享偏好后，旧版可能恢复默认值。切回新版时仍以原生设置为准，旧版后续修改不会自动同步。
- GUI 编辑资料时，CLI 修改同一游戏可能重置尚未保存的表单。请先保存编辑。
- Windows 上停止监控后游戏进程可能仍在运行。请核对进程是否已退出。
- Linux 上停止 Steam 游戏时会读取当前启动配置。运行期间不要改绑 Steam ID，以免停止其他游戏。

## 修改游戏

新增和导入使用默认备份配置，不接受 `autosave` 和 `maxbackups`。请在新增后通过 `games update` 设置，保留数量至少为 1。

游戏新增、更新和删除复用 GUI 的 service；不会联网搜索或识别元数据。修改前先读取游戏详情，核对目标。更新 JSON 可提交现有游戏 DTO 的配置、来源变更和自定义资料，封面替换仍经过统一资产处理流程。

```text
reinacli games create --file game.json
reinacli games import --file games.json
reinacli games delete 123 456
```

新增文件为游戏对象，批量新增文件为对象数组。最小自定义游戏可写为 `{"custom_data":{"name":"游戏名"}}`，默认新增为想玩。`sources` 和 `upsert_sources` 的每条记录都必须提供非空 `external_id`，不支持仅解除 ID 绑定。使用 `remove_sources` 移除整个来源。来源数据必须为对象或空值，共享展示字段检查类型，私有字段继续保留。`delete` 删除库内记录、关联资料和封面，不删除游戏安装目录。

`games import --json` 仅返回 `total`、`success`、`failed`、成功的 `ids` 和逐项 `errors`。错误下标从 0 开始。部分失败时退出码非零，请按结果核对后只重试失败项。需要完整资料时按 ID 调用 `games get`。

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

`custom_data` 按字段更新，未提供的字段保留。将其中某个字段设为 `null` 会移除该字段的自定义覆盖。数组字段按整组替换。未知字段和空修改会被拒绝，其他允许字段见 `reinacli guide games`。写入成功后，主程序通知界面刷新相关缓存。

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
reinacli steam --shortcut "Game.url" --json
reinacli savedata 123
```

来源绑定返回本地游戏 ID 与来源作品 ID。目录扫描默认按可执行文件发现未入库游戏，相对路径按终端的当前目录解析。Steam 扫描可排除已入库游戏。存档命令只列出备份记录和数量。扫描不会自动导入或启动游戏。

`steam --shortcut` 按当前目录解析相对路径，支持 `.url` 和 `.desktop`，需要在本机 Steam 库中找到对应启动项。它与全库扫描返回相同的 `targets` 和 `warnings` 结构，不能同时指定 `--exclude-existing`。用字符串 `steam_launch_id` 保存启动信息。仅商店游戏提供数值 `steam_app_id`，供搜索时使用，无需写入游戏库。

## Agent 和脚本

Agent 无需安装独立 Skill。先执行 `reinacli guide` 阅读通用规则和专题导航，再用 `reinacli guide <专题>` 查询数据格式与工作流，例如 `reinacli guide import`。原先依赖完整指南的脚本请改用 `reinacli guide --all`。所有指南均内嵌于客户端，可离线读取，`--json` 仍返回含 `guide` 字符串的对象。具体语法以 `reinacli help <命令> [子命令]` 为准。CLI 修改仅写入本地库，不触发云端状态或评价同步。


- Agent 和脚本应显式传入 `--json`；默认展示内容不作为解析契约。既有 JSON 调用需要补充此参数。
- Windows 下重定向的 JSON 输出使用 Unicode 转义，解析一次即可还原原文。标准输入和文件使用 UTF-8，可带 BOM。请保留原始搜索结果供 `metadata compose` 使用，避免手动转录来源内容。
- 成功结果写入 stdout，退出码为 `0`；`--json` 保留完整业务数据结构。
- 执行、连接或文件输入失败时，错误写入 stderr，退出码为 `1`；`--json` 返回包含 `status`、`code` 和 `message` 的错误对象。
- 参数用法错误退出码为 `2`，传入 `--json` 时同样输出错误 JSON。`--help`、`--version` 始终输出普通帮助文本，无需主程序运行。
- 先查询、核对 ID，再提交局部修改。不要把连接失败当作空游戏库，也不要对结果不明的写操作自动重试。
- `games get` 包含本地路径等原始游戏资料，处理输出时应遵循用户授权范围。

目前不提供任意 SQL。要从本地目录识别作品并入库，请按 `reinacli guide import` 组合扫描、元数据查询和写入命令。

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
