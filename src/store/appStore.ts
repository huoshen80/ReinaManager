/**
 * @file 全局状态管理
 * @description 使用 Zustand 管理应用全局状态，包括游戏列表、排序、筛选、搜索、UI 状态等，适配 Tauri 与 Web 环境。
 * @module src/store/index
 * @author ReinaManager
 * @copyright AGPL-3.0
 *
 * 主要导出：
 * - useStore：Zustand 全局状态管理
 * - initializeStores：初始化全局状态
 *
 * 依赖：
 * - zustand
 * - zustand/middleware
 * - @/types
 * - @/store/gamePlayStore
 */
import { isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { Update } from "@tauri-apps/plugin-updater";
import { create } from "zustand";
import { persist } from "zustand/middleware";
import {
	DEFAULT_MIXED_SOURCE_KEYS,
	isDeprecatedSource,
	MIXED_SOURCE_KEYS,
	MIXED_SOURCE_MAX_COUNT,
	MIXED_SOURCE_MIN_COUNT,
} from "@/metadata/constants";
import {
	normalizeSourcePriorityOverrides,
	type SourcePriorityOverrides,
} from "@/metadata/data/displayPreferences";
import i18n from "@/providers/i18n";
import { snackbar } from "@/providers/snackBar";
import { type ProxyConfig, settingsService } from "@/services/invoke";
import type { SharedPreferences } from "@/services/invoke/settingsService";
import type { GameType, SortOption, SortOrder } from "@/services/invoke/types";
import type { CloudCollectionSource, GameScanMode, SourceType } from "@/types";
import type {
	CollectionEntitySortField,
	PlayStatusFilter,
} from "@/types/collection";
import { toError } from "@/utils/errors";
import { normalizeTagFilters } from "@/utils/game/tagFilter";
import { getSafeLocale } from "@/utils/locale";
import {
	APP_STORE_VERSION,
	migrateAppStorePersistedState,
} from "./appStoreMigrations";
import { initializeGamePlayTracking } from "./gamePlayStore";

export type SelectedCategory =
	| { type: "real"; id: number }
	| { type: "developer"; key: string }
	| null;

export type DataSourceUpdateMode = "search" | "manualId";
export type StartupPage = "home" | "libraries" | "collection";
export type AddGameMode = "single" | "mixed" | "custom";

export interface ScanPreferences {
	mode: GameScanMode;
	maxDepth: number;
	firstLevelExecutables: boolean;
}

export interface GameFilterSortConfig {
	gameFilterType: GameType;
	playStatusFilter: PlayStatusFilter;
	tagFilters: string[];
	sortOption: SortOption;
	sortOrder: SortOrder;
	showCardSortFieldOverlay: boolean;
}

export interface CollectionGameFilterSortConfig
	extends Omit<GameFilterSortConfig, "sortOption"> {
	sortOption: SortOption | "manual";
}

interface CollectionEntitySortConfig {
	field: CollectionEntitySortField;
	order: SortOrder;
}

const DEFAULT_API_SOURCE: SourceType = "hikarinagi";

/**
 * AppState 全局状态类型定义
 */
export interface AppState {
	// UI 状态
	selectedGameId: number | null;
	addModalOpen: boolean;
	addModalPath: string;
	cloudCollectionImportSource: CloudCollectionSource | null;
	taskManagerOpen: boolean;

	// 排序选项
	sortOption: SortOption;
	sortOrder: SortOrder;
	showCardSortFieldOverlay: boolean;
	applyGameFilterSort: (config: GameFilterSortConfig) => void;

	// 关闭应用时的提醒设置，skip=不再提醒，行为为 'hide' 或 'close'
	skipCloseRemind: boolean;
	defaultCloseAction: "hide" | "close";
	// 设置不再提醒及默认关闭行为
	setSkipCloseRemind: (skip: boolean) => void;
	setDefaultCloseAction: (action: "hide" | "close") => void;

	// 数据自动备份
	scheduledBackupEnabled: boolean;
	scheduledBackupIntervalHours: number;
	autoBackupOnExit: boolean;
	exitBackupMinIntervalHours: number;
	autoBackupRetentionCount: number;
	autoBackupLastSuccessAt: number | null;
	autoBackupLastScheduledAttemptAt: number | null;
	autoBackupLastError: string | null;
	autoBackupSavedataOnGameExit: boolean;
	promptSavePathOnGameExit: boolean;
	pendingSavePathPrompt: {
		gameId: number;
		sessionStartTime: number;
	} | null;
	setScheduledBackupEnabled: (enabled: boolean) => void;
	setScheduledBackupIntervalHours: (hours: number) => void;
	setAutoBackupOnExit: (enabled: boolean) => void;
	setExitBackupMinIntervalHours: (hours: number) => void;
	setAutoBackupRetentionCount: (count: number) => void;
	setAutoBackupLastScheduledAttemptAt: (attemptAt: number) => void;
	setAutoBackupLastResult: (
		successAt: number | null,
		error: string | null,
	) => void;
	setAutoBackupSavedataOnGameExit: (enabled: boolean) => void;
	setPromptSavePathOnGameExit: (enabled: boolean) => void;
	setPendingSavePathPrompt: (
		prompt: { gameId: number; sessionStartTime: number } | null,
	) => void;

	// UI 操作方法
	setSelectedGameId: (id: number | null) => void;
	openAddModal: (path?: string) => void;
	openCloudCollectionImport: (source: CloudCollectionSource) => void;
	closeAddModal: () => void;
	setAddModalPath: (path: string) => void;
	openTaskManager: () => void;
	closeTaskManager: () => void;

	// 初始化
	initialize: () => Promise<void>;

	// 搜索相关
	/** 搜索输入框的原始输入值（即时更新，仅 SearchBox 订阅） */
	searchInput: string;
	setSearchInput: (input: string) => void;
	/** 防抖后的搜索关键词（用于游戏列表过滤） */
	searchKeyword: string;
	setSearchKeyword: (keyword: string) => void;

	// 筛选相关
	gameFilterType: GameType;
	playStatusFilter: PlayStatusFilter;
	tagFilters: string[];
	setTagFilters: (tags: string[]) => void;

	// 展示偏好与来源元数据分别保存，恢复默认时移除对应覆盖值。
	sourcePriorityOverrides: SourcePriorityOverrides;
	preferOriginalName: boolean;
	setDisplayPreferences: (
		overrides: SourcePriorityOverrides,
		preferOriginalName: boolean,
	) => void;

	// 数据来源选择
	addMode: AddGameMode;
	setAddMode: (mode: AddGameMode) => void;
	scanPreferences: ScanPreferences;
	setScanPreferences: (updates: Partial<ScanPreferences>) => void;
	apiSource: SourceType;
	setApiSource: (source: SourceType) => void;
	mixedEnabledSources: SourceType[];
	toggleMixedSource: (source: SourceType) => void;
	kunAutoExpand: boolean;
	setKunAutoExpand: (enabled: boolean) => void;
	hikarinagiAutoExpand: boolean;
	setHikarinagiAutoExpand: (enabled: boolean) => void;
	dataSourceUpdateMode: DataSourceUpdateMode;
	setDataSourceUpdateMode: (mode: DataSourceUpdateMode) => void;

	// NSFW相关
	nsfwFilter: boolean;
	setNsfwFilter: (enabled: boolean) => void;
	nsfwCoverReplace: boolean;
	setNsfwCoverReplace: (enabled: boolean) => void;

	// 卡片交互模式
	cardClickMode: "navigate" | "select";
	setCardClickMode: (mode: "navigate" | "select") => void;

	// 启动默认页面
	startupPage: StartupPage;
	setStartupPage: (page: StartupPage) => void;
	zoomPercent: number;
	setZoomPercent: (percent: number) => void;

	// TAG翻译功能
	tagTranslation: boolean;
	setTagTranslation: (enabled: boolean) => void;

	// 收藏同步开关
	syncBgmCollection: boolean;
	setSyncBgmCollection: (enabled: boolean) => void;
	syncVndbCollection: boolean;
	setSyncVndbCollection: (enabled: boolean) => void;
	syncHikarinagiCollection: boolean;
	setSyncHikarinagiCollection: (enabled: boolean) => void;
	syncKunCollection: boolean;
	setSyncKunCollection: (enabled: boolean) => void;

	// 剧透等级
	spoilerLevel: number;
	setSpoilerLevel: (level: number) => void;

	// 计时模式：playtime = 真实游戏时间（仅活跃时），elapsed = 游戏启动时间（从启动到结束）
	timeTrackingMode: "playtime" | "elapsed";
	setTimeTrackingMode: (mode: "playtime" | "elapsed") => void;

	// 更新窗口状态管理
	showUpdateModal: boolean;
	pendingUpdate: Update | null;
	skippedUpdateVersion: string | null;
	setShowUpdateModal: (show: boolean) => void;
	setPendingUpdate: (update: Update | null) => void;
	setSkippedUpdateVersion: (version: string | null) => void;
	triggerUpdateModal: (update: Update) => void;

	// 分组分类选择状态
	collectionGameFilterSort: CollectionGameFilterSortConfig;
	applyCollectionGameFilterSort: (
		config: CollectionGameFilterSortConfig,
	) => void;
	collectionGameSearch: string;
	setCollectionGameSearch: (value: string) => void;
	currentGroupId: string | null; // 当前选中的分组ID
	selectedCategory: SelectedCategory; // 当前选中的分类
	setCurrentGroup: (groupId: string | null) => void; // 设置当前分组
	setSelectedCategory: (category: SelectedCategory) => void; // 设置当前选中的分类
	collectionEntitySort: CollectionEntitySortConfig;
	setCollectionEntitySort: (
		field: CollectionEntitySortField,
		order: SortOrder,
	) => void;
	developerCategorySort: CollectionEntitySortConfig;
	setDeveloperCategorySort: (
		field: CollectionEntitySortField,
		order: SortOrder,
	) => void;
	collectionGroupSearch: string;
	setCollectionGroupSearch: (value: string) => void;
	collectionCategorySearch: string;
	setCollectionCategorySearch: (value: string) => void;
	developerCategorySearch: string;
	setDeveloperCategorySearch: (value: string) => void;

	// 代理设置
	proxyConfig: ProxyConfig;
	setProxyConfig: (config: ProxyConfig) => void;
	bangumiEchEnabled: boolean;
	setBangumiEchEnabled: (enabled: boolean) => void;
	isSystemProxyActive: boolean;
	setSystemProxyActive: (active: boolean) => void;
}

function sharedFields(state: AppState) {
	const {
		mixedEnabledSources,
		spoilerLevel,
		sourcePriorityOverrides,
		preferOriginalName,
		proxyConfig,
		bangumiEchEnabled,
	} = state;
	return {
		mixedEnabledSources,
		spoilerLevel,
		sourcePriorityOverrides,
		preferOriginalName,
		proxyConfig,
		bangumiEchEnabled,
	};
}

let sharedPreferencesReady = false;
let pending = Promise.resolve();

function currentPreferences(): SharedPreferences {
	const { proxyConfig, ...fields } = sharedFields(useStore.getState());
	return {
		...fields,
		language: getSafeLocale(i18n.language),
		proxyUrl: proxyConfig?.url ?? "",
	};
}

async function applyPreferences({
	language,
	proxyUrl,
	...saved
}: SharedPreferences) {
	if (i18n.language !== language) await i18n.changeLanguage(language);
	useStore.setState({ ...saved, proxyConfig: { url: proxyUrl } });
}

async function initializeSharedPreferences() {
	if (!isTauri() || sharedPreferencesReady) return;
	const saved = await settingsService.initializeSharedPreferences(
		currentPreferences(),
	);
	// 原生端确认保存后，下一次 Zustand 写入才可移除旧字段。
	sharedPreferencesReady = true;
	await applyPreferences(saved);
	try {
		window.localStorage.removeItem("i18nextLng");
	} catch {
		/* 浏览器禁用存储时无需清理。 */
	}
}

// 连续编辑按保存顺序应用，失败时保留最后一次确认的设置。
function changePreferences(
	update: (state: AppState) => Partial<SharedPreferences>,
) {
	pending = pending
		.then(async () => {
			await initializeSharedPreferences();
			const patch = update(useStore.getState());
			if (!Object.keys(patch).length) return;
			const next = { ...currentPreferences(), ...patch };
			await applyPreferences(
				isTauri() ? await settingsService.saveSharedPreferences(next) : next,
			);
		})
		.catch((error) => snackbar.error(toError(error).message));
}

export function saveLanguage(language: string) {
	changePreferences(() => ({ language }));
}

export const useStore = create<AppState>()(
	persist(
		(set, get) => ({
			// UI 状态
			selectedGameId: null,
			addModalOpen: false,
			addModalPath: "",
			cloudCollectionImportSource: null,
			taskManagerOpen: false,

			searchInput: "",
			searchKeyword: "",

			gameFilterType: "all",
			playStatusFilter: "all",
			tagFilters: [],

			// 排序选项默认值
			sortOption: "addtime",
			sortOrder: "asc",
			showCardSortFieldOverlay: false,

			// 关闭应用时的提醒设置，skip=不再提醒，行为为 'hide' 或 'close'
			skipCloseRemind: false,
			defaultCloseAction: "hide",
			// Setter: 不再提醒和默认关闭行为
			setSkipCloseRemind: (skip: boolean) => set({ skipCloseRemind: skip }),
			setDefaultCloseAction: (action: "hide" | "close") =>
				set({ defaultCloseAction: action }),

			// 数据自动备份
			scheduledBackupEnabled: false,
			scheduledBackupIntervalHours: 12,
			autoBackupOnExit: false,
			exitBackupMinIntervalHours: 6,
			autoBackupRetentionCount: 7,
			autoBackupSavedataOnGameExit: false,
			promptSavePathOnGameExit: false,
			pendingSavePathPrompt: null,
			autoBackupLastSuccessAt: null,
			autoBackupLastScheduledAttemptAt: null,
			autoBackupLastError: null,
			setScheduledBackupEnabled: (enabled: boolean) =>
				set({ scheduledBackupEnabled: enabled }),
			setScheduledBackupIntervalHours: (hours: number) => {
				const nextHours = Number.isFinite(hours) ? hours : 1;
				set({
					scheduledBackupIntervalHours: Math.max(1, Math.floor(nextHours)),
				});
			},
			setAutoBackupOnExit: (enabled: boolean) =>
				set({ autoBackupOnExit: enabled }),
			setAutoBackupSavedataOnGameExit: (enabled: boolean) =>
				set({ autoBackupSavedataOnGameExit: enabled }),
			setPromptSavePathOnGameExit: (enabled: boolean) =>
				set({ promptSavePathOnGameExit: enabled }),
			setPendingSavePathPrompt: (prompt) =>
				set({ pendingSavePathPrompt: prompt }),
			setExitBackupMinIntervalHours: (hours: number) => {
				const nextHours = Number.isFinite(hours) ? hours : 0;
				set({
					exitBackupMinIntervalHours: Math.max(0, Math.floor(nextHours)),
				});
			},
			setAutoBackupRetentionCount: (count: number) => {
				const nextCount = Number.isFinite(count) ? count : 1;
				set({
					autoBackupRetentionCount: Math.max(1, Math.floor(nextCount)),
				});
			},
			setAutoBackupLastScheduledAttemptAt: (attemptAt: number) =>
				set({ autoBackupLastScheduledAttemptAt: attemptAt }),
			setAutoBackupLastResult: (
				successAt: number | null,
				error: string | null,
			) =>
				set((state) => ({
					autoBackupLastSuccessAt: successAt ?? state.autoBackupLastSuccessAt,
					autoBackupLastError: error,
				})),

			// 数据来源选择
			addMode: "mixed",
			setAddMode: (mode) => set({ addMode: mode }),
			scanPreferences: {
				mode: "executable",
				maxDepth: 3,
				firstLevelExecutables: false,
			},
			setScanPreferences: (updates) =>
				set((state) => ({
					scanPreferences: { ...state.scanPreferences, ...updates },
				})),
			apiSource: DEFAULT_API_SOURCE,
			setApiSource: (source: SourceType) => {
				set({ apiSource: source });
			},
			sourcePriorityOverrides: {},
			preferOriginalName: false,
			setDisplayPreferences: (overrides, preferOriginalName) =>
				changePreferences(() => ({
					sourcePriorityOverrides: normalizeSourcePriorityOverrides(overrides),
					preferOriginalName,
				})),
			mixedEnabledSources: [...DEFAULT_MIXED_SOURCE_KEYS],
			kunAutoExpand: false,
			setKunAutoExpand: (enabled: boolean) => set({ kunAutoExpand: enabled }),
			hikarinagiAutoExpand: false,
			setHikarinagiAutoExpand: (enabled: boolean) =>
				set({ hikarinagiAutoExpand: enabled }),
			toggleMixedSource: (source: SourceType) => {
				if (!MIXED_SOURCE_KEYS.includes(source)) return;
				changePreferences((state) => {
					const current = state.mixedEnabledSources;
					// 兼容历史配置中的废弃源，但不占在线源的数量名额。
					const deprecatedSources = current.filter(isDeprecatedSource);
					const enabledAfterAdd = MIXED_SOURCE_KEYS.filter(
						(item) => item === source || current.includes(item),
					);
					const nextSources = current.includes(source)
						? MIXED_SOURCE_KEYS.filter(
								(item) => item !== source && current.includes(item),
							)
						: enabledAfterAdd;

					return nextSources.length >= MIXED_SOURCE_MIN_COUNT &&
						nextSources.length <= MIXED_SOURCE_MAX_COUNT
						? { mixedEnabledSources: [...nextSources, ...deprecatedSources] }
						: {};
				});
			},
			dataSourceUpdateMode: "search",
			setDataSourceUpdateMode: (mode: DataSourceUpdateMode) => {
				set({ dataSourceUpdateMode: mode });
			},

			openAddModal: (path?: string) => {
				const nextPath = path ?? get().addModalPath;
				const { addModalOpen, addModalPath } = get();
				if (addModalOpen && addModalPath === nextPath) return;
				set({
					addModalOpen: true,
					addModalPath: nextPath,
					cloudCollectionImportSource: null,
				});
			},
			openCloudCollectionImport: (source) => {
				set({
					addModalOpen: true,
					addModalPath: "",
					cloudCollectionImportSource: source,
				});
			},
			closeAddModal: () => {
				set({ addModalOpen: false, cloudCollectionImportSource: null });
			},
			setAddModalPath: (path: string) => {
				set({ addModalPath: path });
			},
			openTaskManager: () => {
				set({ taskManagerOpen: true });
			},
			closeTaskManager: () => {
				set({ taskManagerOpen: false });
			},

			// NSFW相关
			nsfwFilter: false,
			setNsfwFilter: (enabled: boolean) => {
				set({ nsfwFilter: enabled });
			},
			nsfwCoverReplace: false,
			setNsfwCoverReplace: (enabled: boolean) => {
				set({ nsfwCoverReplace: enabled });
			},

			// 卡片交互模式
			cardClickMode: "navigate",
			setCardClickMode: (mode: "navigate" | "select") => {
				set({ cardClickMode: mode });
			},

			// 启动默认页面
			startupPage: "home",
			setStartupPage: (page: StartupPage) => set({ startupPage: page }),
			zoomPercent: 100,
			setZoomPercent: (percent: number) => set({ zoomPercent: percent }),

			// TAG翻译功能（默认关闭）
			tagTranslation: false,
			setTagTranslation: (enabled: boolean) => {
				set({ tagTranslation: enabled });
			},

			// 收藏同步开关（默认关闭）
			syncBgmCollection: false,
			setSyncBgmCollection: (enabled: boolean) => {
				set({ syncBgmCollection: enabled });
			},
			syncVndbCollection: false,
			setSyncVndbCollection: (enabled: boolean) => {
				set({ syncVndbCollection: enabled });
			},
			syncHikarinagiCollection: false,
			setSyncHikarinagiCollection: (enabled: boolean) => {
				set({ syncHikarinagiCollection: enabled });
			},
			syncKunCollection: false,
			setSyncKunCollection: (enabled: boolean) => {
				set({ syncKunCollection: enabled });
			},

			// 剧透等级
			spoilerLevel: 0,
			setSpoilerLevel: (level: number) => {
				changePreferences(() => ({ spoilerLevel: level }));
			},

			// 计时模式：默认使用活跃时间（真实游戏时间）
			timeTrackingMode: "playtime",
			setTimeTrackingMode: (mode: "playtime" | "elapsed") => {
				set({ timeTrackingMode: mode });
			},
			setSearchInput: (input: string) => {
				set({ searchInput: input });
			},
			setSearchKeyword: (keyword: string) => {
				set({ searchKeyword: keyword });
			},

			// 原子提交筛选与排序，避免草稿调整产生查询参数中间态
			applyGameFilterSort: (config: GameFilterSortConfig) => {
				const normalizedTags = normalizeTagFilters(config.tagFilters);
				const current = get();
				const currentStatus = current.playStatusFilter;
				const nextStatus = config.playStatusFilter;
				const sameStatus = Array.isArray(currentStatus)
					? Array.isArray(nextStatus) &&
						currentStatus.length === nextStatus.length &&
						currentStatus.every((status, index) => status === nextStatus[index])
					: currentStatus === nextStatus;
				if (
					current.gameFilterType === config.gameFilterType &&
					sameStatus &&
					current.sortOption === config.sortOption &&
					current.sortOrder === config.sortOrder &&
					current.showCardSortFieldOverlay ===
						config.showCardSortFieldOverlay &&
					current.tagFilters.length === normalizedTags.length &&
					current.tagFilters.every(
						(tag, index) => tag === normalizedTags[index],
					)
				) {
					return;
				}

				set({
					gameFilterType: config.gameFilterType,
					playStatusFilter: config.playStatusFilter,
					tagFilters: normalizedTags,
					sortOption: config.sortOption,
					sortOrder: config.sortOrder,
					showCardSortFieldOverlay: config.showCardSortFieldOverlay,
				});
			},

			// UI 操作方法
			setSelectedGameId: (id: number | null) => {
				set({ selectedGameId: id });
			},

			setTagFilters: (tags: string[]) => {
				set({ tagFilters: normalizeTagFilters(tags) });
			},

			// 更新窗口状态管理
			showUpdateModal: false,
			pendingUpdate: null,
			skippedUpdateVersion: null,
			setShowUpdateModal: (show: boolean) => {
				set({ showUpdateModal: show });
			},
			setPendingUpdate: (update: Update | null) => {
				set({ pendingUpdate: update });
			},
			setSkippedUpdateVersion: (version: string | null) => {
				set({ skippedUpdateVersion: version });
			},
			triggerUpdateModal: (update: Update) => {
				set({
					pendingUpdate: update,
					showUpdateModal: true,
				});
			},

			// 分组分类选择状态初始值
			collectionGameFilterSort: {
				gameFilterType: "all",
				playStatusFilter: "all",
				tagFilters: [],
				sortOption: "manual",
				sortOrder: "asc",
				showCardSortFieldOverlay: false,
			},
			applyCollectionGameFilterSort: (config) => {
				set({
					collectionGameFilterSort: {
						...config,
						tagFilters: normalizeTagFilters(config.tagFilters),
					},
				});
			},
			collectionGameSearch: "",
			setCollectionGameSearch: (value) => set({ collectionGameSearch: value }),
			currentGroupId: null,
			selectedCategory: null,
			collectionEntitySort: { field: "created_at", order: "asc" },
			developerCategorySort: { field: "game_count", order: "desc" },
			collectionGroupSearch: "",
			collectionCategorySearch: "",
			developerCategorySearch: "",

			// 设置当前分组
			setCurrentGroup: (groupId: string | null) => {
				set({
					currentGroupId: groupId,
					selectedCategory: null,
				});
			},

			// 设置当前选中的分类
			setSelectedCategory: (category: SelectedCategory) => {
				set({ selectedCategory: category });
			},
			setCollectionEntitySort: (field, order) =>
				set({ collectionEntitySort: { field, order } }),
			setDeveloperCategorySort: (field, order) =>
				set({ developerCategorySort: { field, order } }),
			setCollectionGroupSearch: (value: string) => {
				set({ collectionGroupSearch: value });
			},
			setCollectionCategorySearch: (value: string) => {
				set({ collectionCategorySearch: value });
			},
			setDeveloperCategorySearch: (value: string) => {
				set({ developerCategorySearch: value });
			},

			// 代理设置
			proxyConfig: {
				url: "",
			},
			setProxyConfig: (config: ProxyConfig) => {
				changePreferences(() => ({ proxyUrl: config.url }));
			},
			bangumiEchEnabled: false,
			setBangumiEchEnabled: (enabled) =>
				changePreferences(() => ({ bangumiEchEnabled: enabled })),
			isSystemProxyActive: false,
			setSystemProxyActive: (active: boolean) =>
				set({ isSystemProxyActive: active }),

			// 初始化方法
			initialize: async () => {
				// 初始化游戏时间跟踪（数据获取由 React Query 自动触发）
				await initializeGamePlayTracking().catch((error) => {
					console.error("初始化游戏时间跟踪失败:", error);
				});

				// 注册 Windows 系统代理变动监听并获取初始状态（通过版本号防止异步竞态覆盖）
				if (isTauri()) {
					try {
						let eventRevision = 0;
						await listen<{ enabled: boolean }>(
							"system-proxy-changed",
							(event) => {
								eventRevision += 1;
								set({ isSystemProxyActive: event.payload.enabled });
							},
						);
						const initialRevision = eventRevision;
						const enabled = await settingsService.getSystemProxyStatus();
						// 仅在查询期间未收到过更新的系统代理事件时才写入初始查询结果
						if (eventRevision === initialRevision) {
							set({ isSystemProxyActive: enabled });
						}
					} catch (error) {
						console.error("初始化系统代理状态失败:", error);
					}
				}
			},
		}),
		{
			name: "reina-manager-store",
			// 可选：定义哪些字段需要持久化存储
			partialize: (state) => ({
				// 排序偏好
				collectionGameFilterSort: state.collectionGameFilterSort,
				sortOption: state.sortOption,
				sortOrder: state.sortOrder,
				showCardSortFieldOverlay: state.showCardSortFieldOverlay,
				// 筛选偏好
				gameFilterType: state.gameFilterType,
				playStatusFilter: state.playStatusFilter,
				tagFilters: state.tagFilters,
				collectionEntitySort: state.collectionEntitySort,
				developerCategorySort: state.developerCategorySort,
				// 关闭应用相关
				skipCloseRemind: state.skipCloseRemind,
				defaultCloseAction: state.defaultCloseAction,
				autoBackupOnExit: state.autoBackupOnExit,
				autoBackupSavedataOnGameExit: state.autoBackupSavedataOnGameExit,
				promptSavePathOnGameExit: state.promptSavePathOnGameExit,
				scheduledBackupEnabled: state.scheduledBackupEnabled,
				scheduledBackupIntervalHours: state.scheduledBackupIntervalHours,
				exitBackupMinIntervalHours: state.exitBackupMinIntervalHours,
				autoBackupRetentionCount: state.autoBackupRetentionCount,
				autoBackupLastSuccessAt: state.autoBackupLastSuccessAt,
				autoBackupLastScheduledAttemptAt:
					state.autoBackupLastScheduledAttemptAt,
				autoBackupLastError: state.autoBackupLastError,
				// 数据来源选择
				// 自定义模式只在本次运行使用，下次启动恢复为混合模式。
				addMode: state.addMode === "custom" ? "mixed" : state.addMode,
				scanPreferences: state.scanPreferences,
				apiSource: state.apiSource,

				// nsfw相关
				nsfwFilter: state.nsfwFilter,
				nsfwCoverReplace: state.nsfwCoverReplace,
				// 卡片点击模式
				cardClickMode: state.cardClickMode,
				// 启动默认页面
				startupPage: state.startupPage,
				zoomPercent: state.zoomPercent,
				// VNDB标签翻译
				tagTranslation: state.tagTranslation,
				// 收藏同步开关
				syncBgmCollection: state.syncBgmCollection,
				syncVndbCollection: state.syncVndbCollection,
				syncHikarinagiCollection: state.syncHikarinagiCollection,
				syncKunCollection: state.syncKunCollection,

				// 计时模式：playtime 或 elapsed
				timeTrackingMode: state.timeTrackingMode,
				// 跳过的更新版本
				skippedUpdateVersion: state.skippedUpdateVersion,
				// 分组分类选择状态
				currentGroupId: state.currentGroupId,
				selectedCategory: state.selectedCategory,
				// 后端确认迁移成功后，旧字段随下一次持久化移除。
				...(!sharedPreferencesReady ? sharedFields(state) : {}),
				kunAutoExpand: state.kunAutoExpand,
				hikarinagiAutoExpand: state.hikarinagiAutoExpand,
				dataSourceUpdateMode: state.dataSourceUpdateMode,
			}),
			merge: (persisted, current) => {
				const saved = (persisted ?? {}) as Partial<AppState>;
				return {
					...current,
					...saved,
					sourcePriorityOverrides: normalizeSourcePriorityOverrides(
						saved.sourcePriorityOverrides,
					),
					preferOriginalName: saved.preferOriginalName === true,
				};
			},
			version: APP_STORE_VERSION,
			migrate: migrateAppStorePersistedState,
		},
	),
);

/**
 * initializeStores
 * 初始化全局状态，加载游戏与分类数据，并初始化游戏时间跟踪
 */
export const initializeStores = async (): Promise<void> => {
	try {
		await initializeSharedPreferences();
	} catch (error) {
		console.error("偏好加载失败，保留旧配置", toError(error).message);
	}
	await useStore.getState().initialize();
};
