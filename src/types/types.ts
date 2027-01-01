/**
 * @file 类型定义
 * @description 定义全局使用的核心数据类型，包括游戏数据、会话、统计等。
 * @module src/types/index
 * @author ReinaManager
 * @copyright AGPL-3.0
 */

// ==================== 工具类型 ====================

/**
 * 可空类型 - 用于更新操作的三态逻辑
 *
 * 在更新操作中，需要区分三种状态：
 * - undefined: 不修改该字段
 * - null: 显式清空该字段
 * - T: 设置新值
 *
 * 对应 Rust 后端的 Option<Option<T>>
 */
export type Nullable<T> = T | null;

export type JsonValue =
	| string
	| number
	| boolean
	| null
	| JsonValue[]
	| { [key: string]: JsonValue };

/**
 * 深度可空类型 - 将对象的所有属性转换为可空
 */
export type DeepNullable<T> = {
	[K in keyof T]?: Nullable<T[K]>;
};

export interface BatchOperationError {
	index: number;
	message: string;
}

export interface BatchOperationResult {
	total: number;
	success: number;
	failed: number;
	ids?: number[];
	games?: FullGameData[];
	errors: BatchOperationError[];
}

export interface ScanResult {
	name: string;
	path: string;
	executables: string[];
}

export type GameScanMode = "executable" | "first_level_directory" | "steam";
export type GameDirectoryScanMode = Exclude<GameScanMode, "steam">;
export type GameLaunchType = "local" | "steam";

export interface OAuthCredentials {
	access_token: string;
	refresh_token?: Nullable<string>;
	expires_at?: Nullable<number>;
}

export type OAuthProvider = "bgm" | "hikarinagi" | "nextmoe";
export interface OAuthCredentialsMap {
	bgm: BgmAuth;
	hikarinagi: HikarinagiAuth;
	nextmoe: NextmoeAuth;
}
export type OAuthExchangeRequest =
	| { source: "bgm"; code: string }
	| { source: "hikarinagi" | "nextmoe"; code: string; codeVerifier: string };

export type OAuthProfileUpdate =
	| {
			source: "bgm";
			accessToken: string;
			profile: { username: string; nickname: string; expiresAt?: number };
	  }
	| {
			source: "hikarinagi";
			accessToken: string;
			profile: { userId: number; name: string };
	  }
	| {
			source: "nextmoe";
			accessToken: string;
			profile: {
				sub: string;
				name?: Nullable<string>;
				picture?: Nullable<string>;
			};
	  };

export interface OAuthSnapshot<T extends OAuthCredentials = OAuthCredentials> {
	generation: number;
	revision: number;
	auth: T | null;
	expired: boolean;
}

export interface BgmAuth extends OAuthCredentials {
	username?: Nullable<string>;
	nickname?: Nullable<string>;
}

export interface HikarinagiAuth extends OAuthCredentials {
	user_id?: Nullable<number>;
	name?: Nullable<string>;
	scope?: Nullable<string>;
}

/** NextMoe OAuth 授权与其它账号统一保存到用户数据库，不进入偏好 Store。 */
export interface NextmoeAuth extends OAuthCredentials {
	expires_at: number;
	scope: string;
	user_id?: Nullable<string>;
	name?: Nullable<string>;
	avatar?: Nullable<string>;
}

// ==================== 元数据结构 ====================

/**
 * BGM 数据结构（JSON 列嵌入 games 表）
 *
 * 重构后移除 game_id，新增 date 字段
 * 注意：所有可选字段使用 undefined（与 Rust Option::None 对应）
 */
export interface BgmData {
	image?: string;
	name?: string;
	name_cn?: string;
	aliases?: string[];
	summary?: string;
	tags?: string[];
	rank?: number;
	score?: number;
	developer?: string;
	nsfw?: boolean;
	date?: string;
}

/**
 * VNDB 数据结构（JSON 列嵌入 games 表）
 *
 * 重构后移除 game_id，新增 date 字段
 * 注意：多数可选字段使用 undefined；VNDB API 缺失评分/时长时保留 null，避免与 0 混淆
 */
export interface VndbData {
	image?: string;
	name?: string;
	name_cn?: string;
	all_titles?: string[];
	aliases?: string[];
	summary?: string;
	tags?: string[];
	average_hours?: number | null;
	developer?: string;
	score?: number | null;
	nsfw?: boolean;
	date?: string;
}

/**
 * YMGal 数据结构（JSON 列嵌入 games 表）
 *
 * 预留用于 YMGal 数据源
 * 注意：YMGal API 不提供 tags 字段，所有可选字段使用 undefined
 */
export interface YmgalData {
	image?: string;
	name?: string;
	name_cn?: string;
	aliases?: string[];
	summary?: string;
	tags?: never; // YMGal 不支持标签
	developer?: string;
	nsfw?: boolean;
	date?: string;
}

/**
 * Kun 数据结构
 */
export interface KunData {
	image?: string;
	name?: string;
	name_cn?: string;
	all_titles?: string[];
	aliases?: string[];
	summary?: string;
	tags?: string[];
	developer?: string;
	score?: number;
	average_hours?: number;
	nsfw?: boolean;
	date?: string;
}

/**
 * DLsite 数据结构
 */
export interface DlsiteData {
	image?: string;
	name?: string;
	summary?: string;
	tags?: string[];
	developer?: string;
	nsfw?: boolean;
	date?: string;
}

/**
 * ErogameScape 数据结构
 */
export interface ErogameScapeData {
	image?: string;
	name?: string;
	tags?: string[];
	developer?: string;
	score?: number | null;
	nsfw?: boolean;
	date?: string;
}

/**
 * Hikarinagi 数据结构（JSON 列嵌入 games 表）
 */
export interface HikarinagiData {
	image?: string;
	name?: string;
	name_cn?: string;
	all_titles?: string[];
	aliases?: string[];
	summary?: string;
	tags?: string[];
	score?: number | null;
	developer?: string;
	nsfw?: boolean;
	date?: string;
}

/**
 * 自定义数据结构（JSON 列嵌入 games 表）
 *
 * 用于用户手动添加的游戏或自定义元数据
 * 替代原有的 other_data 表和 custom_name/custom_cover 字段
 *
 * 注意：CustomData 是用户可编辑的，支持 null 用于清空字段
 */
export interface CustomData {
	cover_source?: Nullable<SourceType>;
	name?: Nullable<string>;
	aliases?: Nullable<string[]>;
	summary?: Nullable<string>;
	tags?: Nullable<string[]>;
	developer?: Nullable<string>;
	nsfw?: Nullable<boolean>;
	user_rating?: Nullable<number>;
	user_review?: Nullable<string>;
}

export interface SourceScores {
	kun?: number;
	bgm?: number;
	vndb?: number;
	erogamescape?: number;
	hikarinagi?: number;
}

// ==================== 游戏数据类型（DTO 三位一体） ====================

export const SOURCE_TYPES = [
	"bgm",
	"vndb",
	"hikarinagi",
	"ymgal",
	"kun",
	"dlsite",
	"erogamescape",
] as const;
export type SourceType = (typeof SOURCE_TYPES)[number];
export type CloudCollectionSource = Extract<
	SourceType,
	"bgm" | "vndb" | "hikarinagi" | "kun"
>;

export type apiSourceType = SourceType | "mixed";

export function isSourceType(value: string): value is SourceType {
	return SOURCE_TYPES.includes(value as SourceType);
}

/**
 * 数据源 ID 类型
 */
export type IdType = apiSourceType | "custom" | "Whitecloud" | "Playnite";

interface GameRuntimePayload {
	localpath?: Nullable<string>;
	executable?: Nullable<string>;
	launch_type?: GameLaunchType;
	steam_launch_id?: Nullable<string>;
	savepath?: Nullable<string>;
	autosave?: number;
	maxbackups?: number;
	clear?: number;
	le_launch?: number;
	magpie?: number;
}

interface GameCustomPayload {
	custom_data?: Nullable<CustomData>;
}

export interface GameSourceRecord {
	source: string;
	external_id: Nullable<string>;
	data: JsonValue | null;
}

export interface SourceCandidateRecord<TData = unknown> {
	source: SourceType;
	external_id: string;
	data: TData;
}

/**
 * 完整游戏数据 - 对应后端 V2 读取结构（对应数据库 games 表）。
 *
 * 这是后端返回的原始数据格式，用于 UI 渲染和数据展示。
 * 数据库主键必定存在，`sources` 包含聚合的真实元数据（以 JSON 存储）。
 */
export interface FullGameData extends GameRuntimePayload {
	/** 已入库游戏的派生展示字段，不用于构造写入参数。 */
	display: LocalGameDisplay;
	custom_cover?: Nullable<string>;
	cloud_covers?: Partial<Record<SourceType, string>>;
	// --- 主键 ---
	id: number;
	id_type?: IdType | string;
	sources: GameSourceRecord[];
	custom_data?: Nullable<CustomData>;
	date?: string;
	created_at?: number;
	updated_at?: number;
}

/**
 * 游戏元数据草稿 - 来自外部 API 或添加链路，尚未写入数据库
 * 仅包含来源与自定义元数据，本地运行配置在入库边界单独组装
 */
export interface GameMetadataDraft extends GameCustomPayload {
	id_type?: IdType | string;
	sources: SourceCandidateRecord[];
	/** Steam 反查结果已包含完整详情，单源仅对 exact 跳过选择。 */
	steam_match?: "exact" | "candidate";
	/** 仅供分阶段增强使用，最终采用来源时由后端清洗，不写入游戏。 */
	tag_origins?: { source: SourceType | null; name: string }[];
	tag_refs?: SourceCandidateRecord[];
	id?: never;
}

/**
 * 插入游戏参数 - 用于新增游戏（写入用）
 *
 * 特点：
 * - 不包含 id（由数据库自动生成）
 * - 不包含 created_at/updated_at（由数据库自动设置）
 * - id_type 是必需的
 */
export interface InsertGameParams
	extends Omit<
		GameRuntimePayload,
		"localpath" | "executable" | "savepath" | "steam_launch_id"
	> {
	id_type: IdType | string; // 必需字段
	sources: GameSourceRecord[];
	date?: string;
	localpath?: string;
	executable?: string;
	steam_launch_id?: string;
	savepath?: string;
	custom_data?: Nullable<CustomData>;
}

/**
 * 更新游戏参数 - 用于更新游戏（部分更新用）
 *
 * 三态逻辑说明：
 * - undefined（字段不存在）: 不修改该字段
 * - null: 显式将该字段设为 NULL
 * - 具体值: 更新为新值
 *
 * 对应 Rust 后端的 Option<Option<T>> 反序列化
 */
export interface UpdateGameParams {
	custom_cover_path?: Nullable<string>;
	id_type?: IdType | string;

	// --- 核心状态（支持三态） ---
	date?: Nullable<string>;
	localpath?: Nullable<string>;
	executable?: Nullable<string>;
	launch_type?: GameLaunchType;
	steam_launch_id?: Nullable<string>;
	savepath?: Nullable<string>;
	autosave?: Nullable<number>;
	maxbackups?: Nullable<number>;
	clear?: Nullable<number>;
	le_launch?: Nullable<number>;
	magpie?: Nullable<number>;

	// --- 元数据 Payload（支持三态） ---
	custom_data?: Nullable<CustomData>;
	refresh_source_covers?: boolean;
	upsert_sources?: GameSourceRecord[];
	tag_origins?: GameMetadataDraft["tag_origins"];
	tag_refs?: GameMetadataDraft["tag_refs"];
	remove_sources?: string[];
}

/**
 * 更新设置参数 - 用于批量更新用户设置（部分更新用）
 *
 * 三态逻辑说明：
 * - undefined（字段不存在）: 不修改该字段
 * - null: 显式将该字段设为 NULL
 * - 具体值: 更新为新值
 *
 * 对应 Rust 后端的 Option<Option<T>> 反序列化
 */
export interface UpdateSettingsParams {
	vndbToken?: Nullable<string>;
	dbBackupPath?: Nullable<string>;
	installRootPath?: Nullable<string>;
	lePath?: Nullable<string>;
	magpiePath?: Nullable<string>;
	defaultLeLaunch?: boolean;
	defaultMagpie?: boolean;
}

export interface SourceImageOption {
	source: SourceType;
	image: string;
}
export interface SourceSummaryOption {
	source: SourceType;
	summary: string;
}

interface LocalGameDisplay {
	image_source?: SourceType;
	search_names: string[];
	image_sources: SourceType[];
	summary_sources: SourceType[];
	developers: string[];
	// 展平的元数据字段
	image?: string;
	name?: string;
	name_cn?: string;
	summary?: string;
	rank?: number;
	score?: number;
	sourceScores?: SourceScores;
	developer?: string;
	average_hours?: number;
	tags: string[];
	aliases: string[];
	all_titles: string[];
	nsfw: boolean;
}

/**
 * 游戏数据结构 - 展示层
 *
 * 所有字段已展平，用于组件直接消费
 * 注意：所有可选字段使用 undefined（与 Rust 后端保持一致）
 */
export interface GameData
	extends LocalGameDisplay,
		Omit<
			GameRuntimePayload,
			"localpath" | "executable" | "savepath" | "steam_launch_id"
		> {
	custom_cover?: string;
	cloud_covers?: Partial<Record<SourceType, string>>;
	// 基础字段
	id: number;
	id_type?: IdType | string;
	sourceIds: Partial<Record<SourceType, string>>;
	date?: string;
	localpath?: string;
	executable?: string;
	steam_launch_id?: string;
	savepath?: string;
	custom_data?: CustomData;
	created_at?: number;
	updated_at?: number;
}

/**
 * 游戏会话记录
 */
export type TimeTrackingMode = "playtime" | "elapsed";

export interface GameSession {
	session_id: number; // 会话的唯一标识符
	game_id: number; // 游戏的唯一标识符
	start_time: number;
	end_time?: number;
	duration?: number; // 分钟
	date: string;
}

/**
 * 游戏统计数据（原始）
 */
export interface GameStatistics {
	game_id: number; // 游戏的唯一标识符
	total_time: number; // 分钟
	session_count: number;
	last_played?: number;
	daily_stats?: Array<{ date: string; playtime: number }>; // 新格式: [{date: "YYYY-MM-DD", playtime: minutes}, ...]
}

export interface GameLastPlayed {
	game_id: number;
	last_played?: number | null;
}

/**
 * 指定日期范围内的会话开始时段分布。
 */
export interface StatisticsDistribution {
	hourly: number[];
	weekdays: number[];
}

export interface SessionSummary {
	session_count: number;
	first: GameSession | null;
	longest: GameSession | null;
	latest_end: GameSession | null;
}

/** 游戏时间统计 */
export interface GameTimeStats {
	totalMinutes: number; // 总分钟数
	todayMinutes: number; // 今天的分钟数
	sessionCount: number; // 启动次数
	lastPlayed: Date | null; // 最后一次游玩时间
	daily_stats?: Array<{ date: string; playtime: number }>; // 新格式: [{date: "YYYY-MM-DD", playtime: minutes}, ...]
}

/**
 * 游戏时间更新回调类型
 * @param gameId 游戏ID
 * @param minutes 已游玩分钟数
 */
export type TimeUpdateCallback = (gameId: number, minutes: number) => void;

/**
 * 游戏会话结束结果
 */
export interface SessionEndResult {
	recorded: boolean;
	durationMinutes: number;
}

/** 游戏会话结束回调类型 */
export type SessionEndCallback = (
	gameId: number,
	result: SessionEndResult,
) => void | Promise<void>;

/**
 * 停止游戏结果类型
 */
export interface StopGameResult {
	success: boolean;
	message: string;
	terminated_count: number;
}

/**
 * 存档备份记录
 */
export interface SavedataRecord {
	id: number;
	game_id: number;
	file: string; // 对应数据库中的 file 列（备份文件名）
	backup_time: number;
	file_size: number;
}

export type AlbumImageExtension = "png" | "jpg" | "webp" | "bmp";

/** 游戏相册元数据；图片二进制始终保存在受管文件目录中。 */
export interface AlbumImageRecord {
	id: string;
	game_id: number;
	extension: AlbumImageExtension;
	original_name: string;
	width: number;
	height: number;
	sort_order: number;
	created_at: number;
}

export interface AlbumImportFailure {
	source_path: string;
	file_name: string;
	message: string;
}

export interface AlbumImportResult {
	images: AlbumImageRecord[];
	failures: AlbumImportFailure[];
}

export type AlbumDeleteStatus =
	| "deleted"
	| "missing_file"
	| "file_inaccessible"
	| "deleted_with_warning";

export interface AlbumDeleteResult {
	status: AlbumDeleteStatus;
	message?: string | null;
}

/**
 * 日志级别类型
 */
export type LogLevel = "error" | "warn" | "info" | "debug";
