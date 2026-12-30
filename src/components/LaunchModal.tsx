/**
 * @file LaunchModal 组件
 * @description 游戏启动弹窗组件，负责判断游戏是否可启动、是否正在运行，并提供启动按钮，支持国际化。
 * @module src/components/LaunchModal/index
 * @author ReinaManager
 * @copyright AGPL-3.0
 *
 * 主要导出：
 * - LaunchModal：游戏启动弹窗组件
 */

import PlayArrowIcon from "@mui/icons-material/PlayArrow";
import StopIcon from "@mui/icons-material/Stop";
import SyncIcon from "@mui/icons-material/Sync";
import TimerIcon from "@mui/icons-material/Timer";
import {
	Button,
	CircularProgress,
	Dialog,
	DialogActions,
	DialogContent,
	DialogTitle,
	Typography,
} from "@mui/material";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useShallow } from "zustand/react/shallow";
import { SelectedGameGuard } from "@/components/SelectedGameGuard";
import { useGameLaunchFlow } from "@/hooks/features/games/useGameLaunchFlow";
import { snackbar } from "@/providers/snackBar";
import { useGamePlayStore } from "@/store/gamePlayStore";
import type { GameData } from "@/types";
import { getUserErrorMessage } from "@/utils/errors";

/**
 * 格式化游戏时长显示
 * @param minutes 分钟数
 * @param seconds 秒数
 * @returns 格式化的时长字符串，如 "1:23:45" 或 "23:45" 或 "0:05"
 */
const formatPlayTime = (minutes: number, seconds: number): string => {
	const hours = Math.floor(minutes / 60);
	const mins = minutes % 60;
	const secs = seconds;

	if (hours > 0) {
		return `${hours}:${mins.toString().padStart(2, "0")}:${secs.toString().padStart(2, "0")}`;
	}
	return `${mins}:${secs.toString().padStart(2, "0")}`;
};

/**
 * LaunchModal 组件
 * 判断游戏是否可启动、是否正在运行，并渲染启动按钮。
 * 仅本地游戏且未运行时可启动。
 * 运行时显示实时游戏时长。
 * 支持两种计时模式：
 * - playtime: 真实游戏时间（仅活跃时间，通过后端事件更新）
 * - elapsed: 游戏启动时间（从启动到现在的总时间，前端计时器计算）
 *
 * @returns {JSX.Element} 启动按钮或运行中提示
 */
export const LaunchModal = () => {
	const { t } = useTranslation();
	const disabledFallback = (
		<Button startIcon={<PlayArrowIcon />} disabled>
			{t("components.LaunchModal.launchGame", "启动游戏")}
		</Button>
	);

	return (
		<SelectedGameGuard
			fallback={disabledFallback}
			loadingFallback={disabledFallback}
			notFoundFallback={disabledFallback}
		>
			{(selectedGame) => <LaunchModalContent selectedGame={selectedGame} />}
		</SelectedGameGuard>
	);
};

interface LaunchModalContentProps {
	selectedGame: GameData;
}

function LaunchModalContent({ selectedGame }: LaunchModalContentProps) {
	const { t } = useTranslation();
	const selectedGameId = selectedGame.id;
	const {
		launchGame,
		syncLocalPath,
		pendingSavedataCheck,
		isRestoringPreLaunch,
		resolvePreLaunchSavedata,
	} = useGameLaunchFlow();
	const { stopGame, isThisGameRunning, realTimeState } = useGamePlayStore(
		useShallow((s) => ({
			stopGame: s.stopGame,
			isThisGameRunning: s.runningGameIds.has(selectedGameId),
			realTimeState: s.gameRealTimeStates[selectedGameId] ?? null,
		})),
	);
	const hasLocalPath = Boolean(selectedGame.localpath);
	const sessionTimeTrackingMode = realTimeState?.timeTrackingMode;

	// 用于 elapsed 模式下的前端计时器显示
	const timerRef = useRef<HTMLSpanElement>(null);
	const [stopping, setStopping] = useState(false);

	useEffect(() => {
		if (
			sessionTimeTrackingMode !== "elapsed" ||
			!isThisGameRunning ||
			!realTimeState?.startTime
		) {
			return;
		}

		const startTime = realTimeState.startTime;

		const updateDisplay = () => {
			if (!timerRef.current) return;

			const now = Math.floor(Date.now() / 1000);
			const elapsed = now - startTime;
			const minutes = Math.floor(elapsed / 60);
			const seconds = elapsed % 60;
			timerRef.current.textContent = formatPlayTime(minutes, seconds);
		};

		updateDisplay();

		const intervalId = setInterval(updateDisplay, 1000);

		return () => {
			clearInterval(intervalId);
		};
	}, [sessionTimeTrackingMode, isThisGameRunning, realTimeState?.startTime]);

	const handleStartGame = () => {
		void launchGame(selectedGame);
	};

	const handleSyncLocalPath = () => {
		void syncLocalPath(selectedGame);
	};

	const handleStopGame = async () => {
		setStopping(true);
		try {
			const res = await stopGame(selectedGameId);
			if (!res.success) {
				snackbar.error(
					res.message ||
						t("components.LaunchModal.stopFailed", "游戏停止失败:"),
				);
			}
		} catch (error) {
			snackbar.error(
				`${t("components.LaunchModal.stopFailed", "游戏停止失败:")}: ${getUserErrorMessage(error, t)}`,
			);
		} finally {
			setStopping(false);
		}
	};

	const content = (() => {
		if (stopping) {
			return (
				<Button startIcon={<StopIcon />} disabled>
					{t("components.LaunchModal.stoppingGame", "停止游戏中...")}
				</Button>
			);
		}

		if (isThisGameRunning && realTimeState) {
			const { currentSessionMinutes, currentSessionSeconds } = realTimeState;
			const initialTimeDisplay = formatPlayTime(
				currentSessionMinutes,
				currentSessionSeconds,
			);

			const elapsedInitial = realTimeState.startTime
				? Math.floor(Date.now() / 1000) - realTimeState.startTime
				: 0;
			const elapsedInitialDisplay = formatPlayTime(
				Math.floor(elapsedInitial / 60),
				elapsedInitial % 60,
			);

			return (
				<Button
					startIcon={<StopIcon />}
					onClick={handleStopGame}
					className="rounded-2xl"
					color="error"
					variant="outlined"
				>
					<TimerIcon fontSize="small" color="disabled" />
					<Typography
						ref={timerRef}
						className="ml-1"
						variant="button"
						component="span"
						color="textDisabled"
						sx={{ fontVariantNumeric: "tabular-nums" }}
					>
						{sessionTimeTrackingMode === "elapsed"
							? elapsedInitialDisplay
							: initialTimeDisplay}
					</Typography>
				</Button>
			);
		}

		switch (selectedGame.launch_type ?? "local") {
			case "steam":
				return hasLocalPath ? (
					<Button startIcon={<PlayArrowIcon />} onClick={handleStartGame}>
						{t("components.LaunchModal.launchWithSteam", "通过 Steam 启动")}
					</Button>
				) : (
					<Button startIcon={<PlayArrowIcon />} disabled>
						{t(
							"components.LaunchModal.steamMonitorPathMissing",
							"Steam 游戏监控目录缺失，请重新关联",
						)}
					</Button>
				);
			case "local":
				return hasLocalPath ? (
					<Button startIcon={<PlayArrowIcon />} onClick={handleStartGame}>
						{t("components.LaunchModal.launchGame", "启动游戏")}
					</Button>
				) : (
					<Button
						startIcon={<SyncIcon />}
						onClick={handleSyncLocalPath}
						variant="text"
					>
						{t("components.LaunchModal.syncLocalPath", "同步本地")}
					</Button>
				);
		}
	})();

	const formatCheckTime = (timestamp: number | null) =>
		timestamp ? new Date(timestamp * 1000).toLocaleString() : "-";

	const savedataCheckMessage = (() => {
		if (!pendingSavedataCheck) return "";
		const { status, backup_file, backup_content_mtime, local_mtime } =
			pendingSavedataCheck.check;
		if (status === "local_missing") {
			return t(
				"components.LaunchModal.savedataCheck.localMissing",
				"本地存档目录不存在或为空，但检测到可用备份：{{file}}。",
				{ file: backup_file ?? "" },
			);
		}
		if (status === "local_older") {
			return t(
				"components.LaunchModal.savedataCheck.localOlder",
				"本地存档时间（{{localTime}}）早于备份存档时间（{{backupTime}}），是否先恢复备份？",
				{
					localTime: formatCheckTime(local_mtime),
					backupTime: formatCheckTime(backup_content_mtime),
				},
			);
		}
		return t(
			"components.LaunchModal.savedataCheck.unsyncedDiff",
			"本机尚无与最新备份（{{file}}）的同步记录，且本地存档内容与备份不同。本地时间：{{localTime}}，备份时间：{{backupTime}}。",
			{
				file: backup_file ?? "",
				localTime: formatCheckTime(local_mtime),
				backupTime: formatCheckTime(backup_content_mtime),
			},
		);
	})();

	return (
		<>
			{content}
			<Dialog
				open={Boolean(pendingSavedataCheck)}
				onClose={() => {
					if (!isRestoringPreLaunch) {
						void resolvePreLaunchSavedata("cancel");
					}
				}}
				maxWidth="sm"
				fullWidth
			>
				<DialogTitle>
					{t("components.LaunchModal.savedataCheck.title", "启动前存档检查")}
				</DialogTitle>
				<DialogContent>
					<Typography variant="body2" className="leading-relaxed">
						{savedataCheckMessage}
					</Typography>
					{pendingSavedataCheck?.check.backup_file ? (
						<Typography
							variant="caption"
							color="text.secondary"
							className="mt-2 block"
						>
							{t(
								"components.LaunchModal.savedataCheck.backupFile",
								"备份文件：{{file}}",
								{
									file: pendingSavedataCheck.check.backup_file,
								},
							)}
						</Typography>
					) : null}
				</DialogContent>
				<DialogActions>
					<Button
						onClick={() => void resolvePreLaunchSavedata("cancel")}
						disabled={isRestoringPreLaunch}
					>
						{t("components.LaunchModal.savedataCheck.cancel", "取消")}
					</Button>
					<Button
						onClick={() => void resolvePreLaunchSavedata("keep")}
						disabled={isRestoringPreLaunch}
					>
						{t(
							"components.LaunchModal.savedataCheck.keepLocalAndLaunch",
							"保留本地并启动",
						)}
					</Button>
					<Button
						variant="contained"
						onClick={() => void resolvePreLaunchSavedata("restore")}
						disabled={isRestoringPreLaunch}
						startIcon={
							isRestoringPreLaunch ? <CircularProgress size={16} /> : undefined
						}
					>
						{t(
							"components.LaunchModal.savedataCheck.restoreAndLaunch",
							"恢复备份并启动",
						)}
					</Button>
				</DialogActions>
			</Dialog>
		</>
	);
}
