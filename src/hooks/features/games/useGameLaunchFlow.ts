import { useDialogs } from "@toolpad/core/useDialogs";
import { useCallback, useRef } from "react";
import { useTranslation } from "react-i18next";
import { LaunchPathRepairDialog } from "@/components/LaunchPathRepairDialog";
import { PreLaunchSavedataDialog } from "@/components/PreLaunchSavedataDialog";
import { useUpdateGame } from "@/hooks/queries/useGames";
import { saveDataKeys } from "@/hooks/queries/useSavedata";
import { queryClient } from "@/providers/queryClient";
import { snackbar } from "@/providers/snackBar";
import { handleExeFile, splitExecutablePath } from "@/services/fs/fileDialog";
import {
	getLastSyncedBackupId,
	setLastSyncedBackupId,
} from "@/services/fs/savedataSyncState";
import { savedataService } from "@/services/invoke";
import type { PreLaunchSavedataCheckResult } from "@/services/invoke/savedataService";
import { useGamePlayStore } from "@/store/gamePlayStore";
import type { GameData, UpdateGameParams } from "@/types";
import { getUserErrorMessage } from "@/utils/errors";

export function useGameLaunchFlow() {
	const { t } = useTranslation();
	const dialogs = useDialogs();
	const { mutateAsync: updateGame } = useUpdateGame();
	const launchGame = useGamePlayStore((s) => s.launchGame);
	const inFlightLaunchIdsRef = useRef<Set<number>>(new Set());

	const syncLocalPath = useCallback(
		async (game: GameData) => {
			let selectedPath: string | null;
			try {
				selectedPath = await handleExeFile(game.localpath);
			} catch (error) {
				snackbar.error(
					`${t("components.LaunchModal.selectExecutableFailed", "选择可执行文件失败")}: ${getUserErrorMessage(error, t)}`,
				);
				return false;
			}

			if (!selectedPath) return false;

			try {
				const executablePathParts = await splitExecutablePath(selectedPath);
				const updateData: UpdateGameParams = {
					...executablePathParts,
				};

				await updateGame({
					gameId: game.id,
					updates: updateData,
				});
				snackbar.success(t("components.LaunchModal.pathSaved", "路径已保存"));
				return true;
			} catch (error) {
				snackbar.error(
					`${t("components.LaunchModal.pathSaveFailed", "保存路径失败")}: ${getUserErrorMessage(error, t)}`,
				);
				return false;
			}
		},
		[t, updateGame],
	);

	const checkSavedataBeforeLaunch = useCallback(
		async (game: GameData) => {
			const savepath = game.savepath?.trim();
			if (!savepath) return true;

			let result: PreLaunchSavedataCheckResult;
			try {
				result = await savedataService.checkBeforeLaunch(
					game.id,
					getLastSyncedBackupId(game.id),
				);
			} catch (error) {
				console.warn("启动前存档检查失败，继续启动:", error);
				return true;
			}

			if (result.status === "ok" || !result.backup_id) return true;

			const action = await dialogs.open(PreLaunchSavedataDialog, result);
			if (action === "cancel") return false;
			if (action === "keep") {
				setLastSyncedBackupId(game.id, result.backup_id);
				return true;
			}

			try {
				const restoreResult = await savedataService.restoreBackup(
					result.backup_id,
					savepath,
				);
				setLastSyncedBackupId(game.id, result.backup_id);
				if (restoreResult.pre_restore_backup_created) {
					await Promise.all([
						queryClient.invalidateQueries({
							queryKey: saveDataKeys.backups(game.id),
						}),
						queryClient.invalidateQueries({
							queryKey: saveDataKeys.backupCount(game.id),
						}),
					]);
				}
				snackbar.success(
					`${t("pages.Detail.Backup.restoreSuccess", "存档恢复成功")}: ${restoreResult.restored_path}`,
				);
				return true;
			} catch (error) {
				snackbar.error(
					`${t("pages.Detail.Backup.restoreFailed", "恢复失败")}: ${getUserErrorMessage(error, t)}`,
				);
				return false;
			}
		},
		[dialogs, t],
	);

	const executeLaunch = useCallback(
		async (game: GameData) => {
			let result = await launchGame(game.id);
			if (
				game.launch_type !== "steam" &&
				result.status === "failed" &&
				result.path_issue
			) {
				if (!(await dialogs.open(LaunchPathRepairDialog, result.path_issue)))
					return;
				if (!(await syncLocalPath(game))) return;
				result = await launchGame(game.id);
			}
			if (result.status === "failed") {
				snackbar.error(result.message);
			}
		},
		[dialogs, launchGame, syncLocalPath],
	);

	const runLaunch = useCallback(
		async (game: GameData) => {
			// 防止启动前检查或恢复期间双击触发重复弹窗和并发恢复。
			if (inFlightLaunchIdsRef.current.has(game.id)) return;
			inFlightLaunchIdsRef.current.add(game.id);
			try {
				if (game.launch_type === "steam") {
					if (!game.steam_launch_id) {
						snackbar.error(
							t(
								"components.LaunchModal.steamLaunchTargetMissing",
								"Steam 启动项无效，请重新关联",
							),
						);
						return;
					}
					if (!game.localpath) {
						snackbar.error(
							t(
								"components.LaunchModal.steamMonitorPathMissing",
								"Steam 游戏监控目录缺失，请重新关联",
							),
						);
						return;
					}

					if (!(await checkSavedataBeforeLaunch(game))) return;
					await executeLaunch(game);
					return;
				}

				if (!game.localpath || !game.executable) {
					const synced = await syncLocalPath(game);
					if (!synced) return;
				}

				if (!(await checkSavedataBeforeLaunch(game))) return;
				await executeLaunch(game);
			} catch (error) {
				snackbar.error(
					`${t("components.LaunchModal.launchFailed", "游戏启动失败:")}: ${getUserErrorMessage(error, t)}`,
				);
			} finally {
				inFlightLaunchIdsRef.current.delete(game.id);
			}
		},
		[checkSavedataBeforeLaunch, executeLaunch, syncLocalPath, t],
	);

	return {
		launchGame: runLaunch,
		syncLocalPath,
	};
}
