/**
 * @file 存档备份数据查询层
 * @description 使用 React Query 管理存档备份相关的数据获取和操作
 * @module src/hooks/queries/useSaveData
 *
 * 包含：
 * - Key Factory：统一的 Query Key 前缀
 * - Queries：数据获取 hooks
 * - Mutations：数据操作 hooks
 */

import {
	type QueryClient,
	useMutation,
	useQuery,
	useQueryClient,
} from "@tanstack/react-query";
import { useEffect } from "react";
import { createGameSavedataBackup } from "@/services/fs/savedataBackup";
import { savedataService } from "@/services/invoke";
import type { SavedataRecord } from "@/types";
import type { GameId } from "@/types/identity";

// ============================================================================
// Key Factory - 统一的 Query Key 前缀
// ============================================================================

export const saveDataKeys = {
	all: ["saveData"] as const,
	backups: (gameId: GameId) => ["saveData", "backups", gameId] as const,
	backupCount: (gameId: GameId) => ["saveData", "backupCount", gameId] as const,
};

interface CreateBackupParams {
	gameId: GameId;
	savePath: string;
}

interface RestoreBackupParams {
	backup: SavedataRecord;
	savePath: string;
}

// ============================================================================
// Queries - 数据获取 hooks
// ============================================================================

// 用户可直接在资源管理器中变更备份，切回应用时重新扫描。
function useRefreshOnFocus(refetch: () => Promise<unknown>) {
	useEffect(() => {
		const refresh = () => void refetch();
		window.addEventListener("focus", refresh);
		return () => window.removeEventListener("focus", refresh);
	}, [refetch]);
}

/**
 * 获取指定游戏的备份列表
 * @param gameId 游戏 ID
 * @returns QueryResult<SavedataRecord[]>
 */
function useSaveDataBackups(gameId: GameId) {
	const query = useQuery({
		staleTime: 0,
		queryKey: saveDataKeys.backups(gameId),
		queryFn: async () => {
			return savedataService.getSavedataRecords(gameId);
		},
		enabled: !!gameId,
	});
	useRefreshOnFocus(query.refetch);
	return query;
}

export function useSaveDataBackupCount(gameId: GameId) {
	const query = useQuery({
		staleTime: 0,
		queryKey: saveDataKeys.backupCount(gameId),
		queryFn: async () => {
			return savedataService.getSavedataCount(gameId);
		},
	});
	useRefreshOnFocus(query.refetch);
	return query;
}

// ============================================================================
// Mutations - 数据操作 hooks
// ============================================================================

/**
 * 创建备份并同步刷新缓存 普通异步函数
 */
export async function createBackupAndSync(
	queryClient: QueryClient,
	{ gameId, savePath }: CreateBackupParams,
) {
	const backupInfo = await createGameSavedataBackup(gameId, savePath);

	await queryClient.invalidateQueries({
		queryKey: saveDataKeys.backups(gameId),
	});
	await queryClient.invalidateQueries({
		queryKey: saveDataKeys.backupCount(gameId),
	});

	return backupInfo;
}

/**
 * 创建备份
 */
function useCreateBackup() {
	const queryClient = useQueryClient();

	return useMutation({
		mutationFn: async ({ gameId, savePath }: CreateBackupParams) => {
			return createBackupAndSync(queryClient, { gameId, savePath });
		},
	});
}

/**
 * 删除备份
 */
function useDeleteBackup() {
	const queryClient = useQueryClient();

	return useMutation({
		mutationFn: async (backup: SavedataRecord) => {
			return savedataService.deleteBackup(backup.game_id, backup.file);
		},
		onSettled: (_, __, variables) => {
			// 无论成功失败都刷新备份列表
			queryClient.invalidateQueries({
				queryKey: saveDataKeys.backups(variables.game_id),
			});
			queryClient.invalidateQueries({
				queryKey: saveDataKeys.backupCount(variables.game_id),
			});
		},
	});
}

/**
 * 恢复备份
 */
function useRestoreBackup() {
	return useMutation({
		mutationFn: async ({ backup, savePath }: RestoreBackupParams) => {
			// 恢复备份，并将后端确定的实际恢复路径返回给页面
			return savedataService.restoreBackup(
				backup.game_id,
				backup.file,
				savePath,
			);
		},
	});
}

/**
 * 组合存档备份查询 + mutations
 * 用于页面层单入口消费
 */
export function useSaveDataResources(gameId: GameId) {
	const backupsQuery = useSaveDataBackups(gameId);

	const createBackupMutation = useCreateBackup();
	const deleteBackupMutation = useDeleteBackup();
	const restoreBackupMutation = useRestoreBackup();

	return {
		// queries
		backupsQuery,

		// mutations
		createBackupMutation,
		deleteBackupMutation,
		restoreBackupMutation,
	};
}
