import { useDialogs } from "@toolpad/core/useDialogs";
import { useCallback, useState } from "react";
import { useTranslation } from "react-i18next";
import { LaunchPathRepairDialog } from "@/components/LaunchPathRepairDialog";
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

export interface PendingSavedataCheck {
	game: GameData;
	check: PreLaunchSavedataCheckResult;
}

export function useGameLaunchFlow() {
	const { t } = useTranslation();
	const dialogs = useDialogs();
	const { mutateAsync: updateGame } = useUpdateGame();
	const launchGame = useGamePlayStore((s) => s.launchGame);
	const [pendingSavedataCheck, setPendingSavedataCheck] =
		useState<PendingSavedataCheck | null>(null);
	const [isRestoringPreLaunch, setIsRestoringPreLaunch] = useState(false);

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

	const checkSavedataBeforeLaunch = useCallback(async (game: GameData) => {
		if (!game.savepath?.trim()) return true;
		try {
			const result = await savedataService.checkBeforeLaunch(
				game.id,
				getLastSyncedBackupId(game.id),
			);
			if (result.status !== "ok" && result.backup_id) {
				setPendingSavedataCheck({ game, check: result });
				return false;
			}
		} catch (error) {
			console.warn("启动前存档检查失败，继续启动:", error);
		}
		return true;
	}, []);

	const runLaunch = useCallback(
		async (game: GameData) => {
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

					const shouldProceed = await checkSavedataBeforeLaunch(game);
					if (!shouldProceed) return;
					await executeLaunch(game);
					return;
				}

				if (!game.localpath || !game.executable) {
					const synced = await syncLocalPath(game);
					if (!synced) return;
				}

				const shouldProceed = await checkSavedataBeforeLaunch(game);
				if (!shouldProceed) return;
				await executeLaunch(game);
			} catch (error) {
				snackbar.error(
					`${t("components.LaunchModal.launchFailed", "游戏启动失败:")}: ${getUserErrorMessage(error, t)}`,
				);
			}
		},
		[checkSavedataBeforeLaunch, executeLaunch, syncLocalPath, t],
	);

	const resolvePreLaunchSavedata = useCallback(
		async (action: "restore" | "keep" | "cancel") => {
			if (!pendingSavedataCheck) return;
			const { game, check } = pendingSavedataCheck;
			if (action === "cancel") {
				setPendingSavedataCheck(null);
				return;
			}
			if (action === "keep") {
				if (check.backup_id) {
					setLastSyncedBackupId(game.id, check.backup_id);
				}
				setPendingSavedataCheck(null);
				await executeLaunch(game);
				return;
			}
			if (!check.backup_id || !game.savepath) {
				setPendingSavedataCheck(null);
				return;
			}
			setIsRestoringPreLaunch(true);
			try {
				const restoreResult = await savedataService.restoreBackup(
					check.backup_id,
					game.savepath,
				);
				setLastSyncedBackupId(game.id, check.backup_id);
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
				setPendingSavedataCheck(null);
				await executeLaunch(game);
			} catch (error) {
				snackbar.error(
					`${t("pages.Detail.Backup.restoreFailed", "恢复失败")}: ${getUserErrorMessage(error, t)}`,
				);
			} finally {
				setIsRestoringPreLaunch(false);
			}
		},
		[executeLaunch, pendingSavedataCheck, t],
	);

	return {
		launchGame: runLaunch,
		syncLocalPath,
		pendingSavedataCheck,
		isRestoringPreLaunch,
		resolvePreLaunchSavedata,
	};
}
