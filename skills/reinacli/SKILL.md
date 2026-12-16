---
name: reinacli
description: 使用 ReinaManager 的 reinacli 操作用户的本地游戏库。适用于搜索和整理游戏、刮削或补全资料、管理收藏、统计游玩时间、启动或停止游戏、备份或还原游戏库。仅在用户要实际操作或查询 ReinaManager 游戏库时使用。
---

# ReinaManager 游戏库助手

先执行 `reinacli guide` 获取安装版本的工作流，用 `reinacli help <命令> [子命令]` 核对参数。找不到命令时检查主程序同目录的 reinacli。普通调用可自动唤醒后台。只有用户明确指定开发库时才为整组命令加 `--dev`。

## 定位目标

- 机器读取时加 `--json`，解析 stdout，检查退出码和 stderr。分页查询按 `next_offset` 继续，保持筛选条件一致。大库避免一次读取所有详情。
- 用 `games list --query "名称"` 找本地 ID，再用 `games get <id>` 确认版本。外部作品 ID 要与来源配对，不能当作本地 ID。多个候选无法区分时先请用户选择。
- 查看收藏先查 `collections list` 和 `collections list --parent-id <分组ID>`。增减成员优先用 `add`、`remove`。替换或重排前读取完整成员列表。

## 刮削与整理

1. 用 `search "作品名" --sources bgm,vndb` 搜索。检查失败来源，确认候选所属版本。BGM 和 VNDB 的完整候选可按 guide 中的示例转为草稿。其他来源用 `metadata get --source <来源> --id <外部ID>` 获取一次详情。
2. 补全关联时检查 Kun 或 Hikarinagi 详情里的 `data: null` 记录。仅按明确的关联 ID 补查一层，跳过已有完整资料。用 `games bindings <来源>` 核对归属，遇到冲突或身份不明时保留旧资料并报告。
3. 单源草稿可直接交给 `games update <id> --file draft.json`，会切换展示来源。保留原展示方式时只传 `upsert_sources`。采用多个完整来源时每源一条，按需设置 `id_type` 为 `mixed`。新增游戏用 `games create` 和 `sources`。未查到或请求失败的来源不要删除。
4. 写入使用 UTF-8 JSON 文件或 `--file -`。按游戏拆分大批次。写后核对实际结果，超时或部分成功先回读，避免重复写入。

## 游戏与统计

- `games running` 列出当前主程序监控的会话。用户要求启动时用 `games launch <id>`，仅在需要按总经过时间计时时加 `--elapsed`。启动后回查状态。
- `games stop <id>` 会终止进程，可能丢失未保存进度。仅对用户明确要求停止的游戏执行，结束后再查运行列表。不要为了还原数据库自行停止游戏。
- 汇总时长用 `stats summary`，查单款游戏用 `stats game <id>`、`stats sessions <id>`，按时间分析用 `stats distribution`。区分本次活跃秒数与已结算的分钟数。

## 备份和还原

- 先用 `app status --json` 检查现有实例。托盘隐藏仍算 GUI。需要退出且用户已授权时用 `app quit` 正常退出整个主程序，运行游戏或安装任务期间不要强制退出。用 `app status` 确认状态，这两条命令都不会唤醒主程序。

- `database backup` 创建数据库与自定义封面的备份包。向用户报告返回的路径。游戏存档单独管理，`savedata <id>` 只查询备份记录。
- 仅当用户已明确要求用指定文件替换当前游戏库时执行 `database restore "<路径>" --confirm`。先核对目标环境和文件。7z 会替换数据库和自定义封面，db 只替换数据库。GUI 需退出，后台不能有正在运行的游戏或安装任务。
- 保护备份失败时停止。还原失败时保留并报告恢复路径，不反复尝试。成功后后台退出，下一次命令会重新唤醒主程序，回读游戏库核对结果。
- 收到 `manual_recovery_required` 时停止操作，可用 `app status` 重读提示。先向用户报告所有路径，提醒用户退出后手动恢复。恢复完成前不要重新启动或调用会唤醒后台的命令。
