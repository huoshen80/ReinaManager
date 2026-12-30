import FolderOpenIcon from "@mui/icons-material/FolderOpen";
import InsertDriveFileOutlinedIcon from "@mui/icons-material/InsertDriveFileOutlined";
import {
	Button,
	CircularProgress,
	Dialog,
	DialogActions,
	DialogContent,
	DialogTitle,
	IconButton,
	InputAdornment,
	Stack,
	Tooltip,
	Typography,
} from "@mui/material";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useShallow } from "zustand/react/shallow";
import { PathInput } from "@/components/PathInput";
import { gameKeys } from "@/hooks/queries/useGames";
import { createBackupAndSync } from "@/hooks/queries/useSavedata";
import { queryClient } from "@/providers/queryClient";
import { snackbar } from "@/providers/snackBar";
import { handleFolder, handleSaveDataFile } from "@/services/fs/fileDialog";
import { fileService, gameService } from "@/services/invoke";
import { useStore } from "@/store/appStore";
import type { FullGameData } from "@/types";
import { getUserErrorMessage } from "@/utils/errors";

export function SavePathPromptHandler() {
	const { t } = useTranslation();
	const { pendingGameId, setPendingGameId } = useStore(
		useShallow((s) => ({
			pendingGameId: s.pendingSavePathPromptGameId,
			setPendingGameId: s.setPendingSavePathPromptGameId,
		})),
	);
	const [game, setGame] = useState<FullGameData | null>(null);
	const [savePath, setSavePath] = useState("");
	const [saving, setSaving] = useState(false);

	useEffect(() => {
		if (!pendingGameId) {
			setGame(null);
			setSavePath("");
			return;
		}
		let cancelled = false;
		void gameService
			.getGameById(pendingGameId)
			.then((fetched) => {
				if (cancelled) return;
				if (!fetched || fetched.savepath?.trim()) {
					setPendingGameId(null);
					return;
				}
				setGame(fetched);
				setSavePath("");
			})
			.catch((error) => {
				console.error("获取游戏信息失败:", error);
				if (!cancelled) setPendingGameId(null);
			});
		return () => {
			cancelled = true;
		};
	}, [pendingGameId, setPendingGameId]);

	const handleClose = () => {
		if (saving) return;
		setPendingGameId(null);
	};

	const handlePickDirectory = async () => {
		if (!game) return;
		const selected = await handleFolder(game.localpath ?? "");
		if (selected) {
			const folded = await fileService.foldSavedataPath(
				selected,
				game.localpath,
			);
			setSavePath(folded);
		}
	};

	const handlePickFile = async () => {
		if (!game) return;
		const selected = await handleSaveDataFile(game.localpath ?? "");
		if (selected) {
			const folded = await fileService.foldSavedataPath(
				selected,
				game.localpath,
			);
			setSavePath(folded);
		}
	};

	const handleSave = async () => {
		if (!game) return;
		const trimmed = savePath.trim();
		if (!trimmed) return;
		setSaving(true);
		try {
			await gameService.updateGame(game.id, { savepath: trimmed });
			await queryClient.invalidateQueries({ queryKey: gameKeys.all });
			snackbar.success(t("components.SavePathPrompt.saved", "存档路径已保存"));
			if (
				useStore.getState().autoBackupSavedataOnGameExit ||
				game.autosave === 1
			) {
				try {
					const backupInfo = await createBackupAndSync(queryClient, {
						gameId: game.id,
						savePath: trimmed,
					});
					if (!backupInfo.skipped) {
						snackbar.success(
							t("pages.Detail.Backup.backupSuccess", "备份创建成功"),
						);
					}
				} catch (backupError) {
					snackbar.error(
						`${t("pages.Detail.Backup.backupFailed", "备份失败")}: ${getUserErrorMessage(backupError, t)}`,
					);
				}
			}
			setPendingGameId(null);
		} catch (error) {
			snackbar.error(
				`${t("components.SavePathPrompt.saveFailed", "存档路径保存失败")}: ${getUserErrorMessage(error, t)}`,
			);
		} finally {
			setSaving(false);
		}
	};

	const displayName = game?.name_cn || game?.name || "";

	return (
		<Dialog open={Boolean(game)} onClose={handleClose} maxWidth="sm" fullWidth>
			<DialogTitle>
				{t("components.SavePathPrompt.title", "设置游戏存档路径")}
			</DialogTitle>
			<DialogContent>
				<Typography variant="body2" className="mb-3 leading-relaxed">
					{t(
						"components.SavePathPrompt.description",
						"「{{name}}」尚未设置存档路径，是否现在选择并保存？",
						{ name: displayName },
					)}
				</Typography>
				<PathInput
					pathType="file-or-directory"
					gameDir={game?.localpath}
					fullWidth
					value={savePath}
					onChange={setSavePath}
					disabled={saving}
					placeholder={t(
						"pages.Detail.Backup.selectSaveDataPath",
						"请选择存档文件或文件夹",
					)}
					endAdornment={
						<InputAdornment position="end">
							<Stack direction="row" spacing={0.25}>
								<Tooltip
									title={t(
										"pages.Detail.Backup.selectSaveDataDirectory",
										"选择存档文件夹",
									)}
								>
									<IconButton
										onClick={() => void handlePickDirectory()}
										disabled={saving}
										edge="end"
										size="small"
									>
										<FolderOpenIcon />
									</IconButton>
								</Tooltip>
								<Tooltip
									title={t(
										"pages.Detail.Backup.selectSaveDataFile",
										"选择存档文件",
									)}
								>
									<IconButton
										onClick={() => void handlePickFile()}
										disabled={saving}
										edge="end"
										size="small"
									>
										<InsertDriveFileOutlinedIcon />
									</IconButton>
								</Tooltip>
							</Stack>
						</InputAdornment>
					}
				/>
			</DialogContent>
			<DialogActions>
				<Button onClick={handleClose} disabled={saving}>
					{t("components.SavePathPrompt.skip", "暂不设置")}
				</Button>
				<Button
					variant="contained"
					onClick={() => void handleSave()}
					disabled={saving || !savePath.trim()}
					startIcon={saving ? <CircularProgress size={16} /> : undefined}
				>
					{t("components.SavePathPrompt.save", "保存")}
				</Button>
			</DialogActions>
		</Dialog>
	);
}
