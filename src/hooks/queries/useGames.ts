/**
 * @file 游戏数据查询层
 * @description 使用 React Query 管理游戏列表、详情和增删改操作
 */

import {
	keepPreviousData,
	type QueryClient,
	useMutation,
	useQuery,
	useQueryClient,
} from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import {
	appendGamesToCaches,
	patchGameCaches,
	patchManyGameCaches,
	removeGamesFromCaches,
} from "@/hooks/queries/gameCachePatch";
import { albumKeys } from "@/hooks/queries/useAlbums";
import { getDisplayPreferences } from "@/metadata/data/displayPreferences";
import type { GameType, SortOption, SortOrder } from "@/services/invoke";
import { gameService } from "@/services/invoke";
import type { LibraryEnrichmentItem } from "@/services/librarySourceEnrichment";
import { useStore } from "@/store/appStore";
import type {
	BatchOperationResult,
	InsertGameParams,
	SourceType,
	UpdateGameParams,
} from "@/types";

const listRelevantUpdateFields = new Set<keyof UpdateGameParams>([
	"id_type",
	"date",
	"localpath",
	"clear",
	"custom_data",
	"upsert_sources",
	"remove_sources",
]);

function shouldInvalidateGameLists(updates: UpdateGameParams): boolean {
	return Object.keys(updates).some((field) =>
		listRelevantUpdateFields.has(field as keyof UpdateGameParams),
	);
}

function shouldInvalidateSourceIdCaches(updates: UpdateGameParams): boolean {
	return Boolean(
		updates.remove_sources?.some(
			(source) => source === "bgm" || source === "vndb",
		) ||
			updates.upsert_sources?.some(
				(record) => record.source === "bgm" || record.source === "vndb",
			),
	);
}

function invalidateSourceIdCaches(queryClient: QueryClient) {
	queryClient.invalidateQueries({ queryKey: gameKeys.bgmIds() });
	queryClient.invalidateQueries({ queryKey: gameKeys.vndbIds() });
}

export const gameKeys = {
	all: ["games"] as const,
	library: (key = librarySnapshot()) =>
		[...gameKeys.all, "library", key] as const,
	index: () => [...gameKeys.all, "index"] as const,
	idLists: () => [...gameKeys.all, "idList"] as const,
	idList: (params: {
		gameType: GameType;
		sortOption: SortOption;
		sortOrder: SortOrder;
		language: string;
		titlePriority?: readonly SourceType[];
		preferOriginalName?: boolean;
	}) => [...gameKeys.idLists(), params] as const,
	vndbIds: () => [...gameKeys.all, "vndbIds"] as const,
	bgmIds: () => [...gameKeys.all, "bgmIds"] as const,
};

export function invalidateLastPlayedGameLists(queryClient: QueryClient) {
	// 收藏和主库共享排序查询；未显示的类型、语言和方向也必须在下次读取时刷新。
	return queryClient.invalidateQueries({
		queryKey: [...gameKeys.idLists(), { sortOption: "lastplayed" }],
		refetchType: "active",
	});
}

function useAllGames() {
	const preferences = useStore(getDisplayPreferences);
	return useQuery({
		queryKey: gameKeys.library(preferences.key),
		queryFn: () => gameService.getAllGames(),
		// 来源顺序改变后释放旧聚合，避免切回时命中已经过时的游戏库。
		gcTime: 0,
		placeholderData: keepPreviousData,
	});
}

/**
 * 查询排序/筛选后的游戏 ID 列表（轻量 IPC）
 *
 * 与 useAllGames（返回全量 FullGameData）不同：
 * 本函数通过后端 find_game_ids 命令只获取 ID 数组，
 * 前端已缓存完整数据，切换排序/筛选时 IPC 传输量从数 MB 降到数 KB。
 */
function useGameIdList(
	gameType: GameType,
	sortOption: SortOption,
	sortOrder: SortOrder,
	enabled = true,
) {
	const { i18n } = useTranslation();
	const language = i18n.language;
	const preferences = useStore(getDisplayPreferences);
	const titlePriority =
		sortOption === "namesort" ? preferences.priorities.title : undefined;
	const preferOriginalName =
		sortOption === "namesort" ? preferences.preferOriginalName : undefined;

	return useQuery({
		queryKey: gameKeys.idList({
			gameType,
			sortOption,
			sortOrder,
			language,
			titlePriority,
			preferOriginalName,
		}),
		enabled,
		queryFn: () => gameService.getGameIds(gameType, sortOption, sortOrder),
		placeholderData: keepPreviousData,
	});
}

function useAllVndbIds() {
	return useQuery({
		queryKey: gameKeys.vndbIds(),
		queryFn: () => gameService.getAllVndbIds(),
	});
}

function useAllBgmIds() {
	return useQuery({
		queryKey: gameKeys.bgmIds(),
		queryFn: () => gameService.getAllBgmIds(),
	});
}

// 保存期间切换来源顺序时，旧回包不能混入新偏好的聚合。
export function librarySnapshot() {
	return getDisplayPreferences(useStore.getState()).key;
}

export function canPatchLibrary(
	queryClient: QueryClient,
	snapshot: string | undefined,
) {
	const key = gameKeys.library();
	if (
		snapshot === librarySnapshot() &&
		!queryClient.isFetching({ queryKey: key, exact: true })
	)
		return true;
	// 首次读取尚无数据时，直接失效可能复用写入前的请求。
	void queryClient
		.cancelQueries({ queryKey: key, exact: true })
		.then(() => queryClient.invalidateQueries({ queryKey: key, exact: true }));
	return false;
}

function useAddGame() {
	const queryClient = useQueryClient();

	return useMutation({
		onMutate: librarySnapshot,
		mutationFn: (gameParams: InsertGameParams) =>
			gameService.insertGame(gameParams),
		onSuccess: async (insertedGame, _params, snapshot) => {
			const needsRefresh =
				canPatchLibrary(queryClient, snapshot) &&
				!appendGamesToCaches(queryClient, gameKeys, [insertedGame]);
			if (needsRefresh) {
				await queryClient.invalidateQueries({
					queryKey: gameKeys.library(),
					exact: true,
				});
			}
			await queryClient.invalidateQueries({ queryKey: gameKeys.idLists() });
			invalidateSourceIdCaches(queryClient);
			await queryClient.invalidateQueries({ queryKey: ["collections"] });
		},
	});
}

function useBatchAddGames() {
	const queryClient = useQueryClient();

	return useMutation({
		onMutate: librarySnapshot,
		mutationFn: (games: InsertGameParams[]): Promise<BatchOperationResult> =>
			gameService.insertGamesBatch(games),
		onSuccess: (result, _params, snapshot) => {
			if (result.success === 0) {
				return;
			}
			const needsRefresh =
				canPatchLibrary(queryClient, snapshot) &&
				!appendGamesToCaches(queryClient, gameKeys, result.games ?? []);
			if (needsRefresh) {
				queryClient.invalidateQueries({
					queryKey: gameKeys.library(),
					exact: true,
				});
			}
			queryClient.invalidateQueries({ queryKey: gameKeys.idLists() });
			invalidateSourceIdCaches(queryClient);
			queryClient.invalidateQueries({ queryKey: ["collections"] });
		},
	});
}

function useDeleteGame() {
	const queryClient = useQueryClient();

	return useMutation({
		onMutate: librarySnapshot,
		mutationFn: (gameId: number) => gameService.deleteGame(gameId),
		onSuccess: (_, gameId, snapshot) => {
			// 乐观更新：立即从缓存中移除已删除的游戏
			if (canPatchLibrary(queryClient, snapshot))
				removeGamesFromCaches(queryClient, gameKeys, [gameId]);
			queryClient.removeQueries({ queryKey: albumKeys.forGame(gameId) });
			queryClient.invalidateQueries({ queryKey: gameKeys.idLists() });
			queryClient.invalidateQueries({ queryKey: ["collections"] });
			queryClient.invalidateQueries({ queryKey: ["stats"] });
		},
	});
}

function useDeleteGames() {
	const queryClient = useQueryClient();

	return useMutation({
		onMutate: librarySnapshot,
		mutationFn: (gameIds: number[]) => gameService.deleteGames(gameIds),
		onSuccess: (_, gameIds, snapshot) => {
			// 乐观更新：立即从缓存中移除已删除的游戏
			if (canPatchLibrary(queryClient, snapshot))
				removeGamesFromCaches(queryClient, gameKeys, gameIds);
			for (const gameId of gameIds) {
				queryClient.removeQueries({ queryKey: albumKeys.forGame(gameId) });
			}
			queryClient.invalidateQueries({ queryKey: gameKeys.idLists() });
			queryClient.invalidateQueries({ queryKey: ["collections"] });
			queryClient.invalidateQueries({ queryKey: ["stats"] });
		},
	});
}

function useUpdateGame() {
	const queryClient = useQueryClient();

	return useMutation({
		onMutate: librarySnapshot,
		mutationFn: ({
			gameId,
			updates,
		}: {
			gameId: number;
			updates: UpdateGameParams;
		}) => gameService.updateGame(gameId, updates),
		onSuccess: (updatedFullGame, { updates }, snapshot) => {
			if (canPatchLibrary(queryClient, snapshot))
				patchGameCaches(queryClient, gameKeys, updatedFullGame);

			if (shouldInvalidateGameLists(updates)) {
				queryClient.invalidateQueries({ queryKey: gameKeys.idLists() });
			}
			if (shouldInvalidateSourceIdCaches(updates)) {
				invalidateSourceIdCaches(queryClient);
			}
		},
	});
}

export function useApplyLibraryEnrichment() {
	const queryClient = useQueryClient();
	return useMutation({
		onMutate: librarySnapshot,
		mutationFn: async (items: LibraryEnrichmentItem[]) => {
			const { applyLibraryEnrichment } = await import(
				"@/services/librarySourceEnrichment"
			);
			return applyLibraryEnrichment(items);
		},
		onSuccess: ({ games }, _params, snapshot) => {
			if (!games.length) return;
			if (canPatchLibrary(queryClient, snapshot))
				patchManyGameCaches(queryClient, gameKeys, games);
			queryClient.invalidateQueries({ queryKey: gameKeys.idLists() });
			invalidateSourceIdCaches(queryClient);
		},
	});
}

export {
	useAddGame,
	useAllBgmIds,
	useAllGames,
	useAllVndbIds,
	useBatchAddGames,
	useDeleteGame,
	useDeleteGames,
	useGameIdList,
	useUpdateGame,
};
