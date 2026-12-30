import FolderOpenIcon from "@mui/icons-material/FolderOpen";
import InsertDriveFileOutlinedIcon from "@mui/icons-material/InsertDriveFileOutlined";
import {
	Box,
	Button,
	CircularProgress,
	Dialog,
	DialogActions,
	DialogContent,
	DialogTitle,
	IconButton,
	InputAdornment,
	List,
	ListItemButton,
	ListItemText,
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
import { getDisplayGameData } from "@/metadata/data/dataTransform";
import { queryClient } from "@/providers/queryClient";
import { snackbar } from "@/providers/snackBar";
import { handleFolder, handleSaveDataFile } from "@/services/fs/fileDialog";
import { fileService, gameService, savedataService } from "@/services/invoke";
import type { SavedataCandidate } from "@/services/invoke/savedataService";
import { useStore } from "@/store/appStore";
import type { FullGameData } from "@/types";
import { getUserErrorMessage } from "@/utils/errors";
import { getGameDisplayName } from "@/utils/game";

function resolvePromptGameName(game: FullGameData | null): string {
	if (!game) return "";
	const displayName = getGameDisplayName(getDisplayGameData(game)).trim();
	if (displayName) return displayName;
	const folderName = game.localpath
		?.replace(/[\\/]+$/, "")
		.split(/[\\/]/)
		.pop();
	return folderName || `#${game.id}`;
}

export function SavePathPromptHandler() {
	const { t } = useTranslation();
	const { pendingPrompt, setPendingPrompt } = useStore(
		useShallow((s) => ({
			pendingPrompt: s.pendingSavePathPrompt,
			setPendingPrompt: s.setPendingSavePathPrompt,
		})),
	);
	const [game, setGame] = useState<FullGameData | null>(null);
	const [savePath, setSavePath] = useState("");
	const [saving, setSaving] = useState(false);
	const [candidates, setCandidates] = useState<SavedataCandidate[]>([]);
	const [scanning, setScanning] = useState(false);

	useEffect(() => {
		if (!pendingPrompt) {
			setGame(null);
			setSavePath("");
			setCandidates([]);
			setScanning(false);
			return;
		}
		let cancelled = false;
		setCandidates([]);
		setScanning(true);
		void gameService
			.getGameById(pendingPrompt.gameId)
			.then(async (fetched) => {
				if (cancelled) return;
				if (!fetched || fetched.savepath?.trim()) {
					setPendingPrompt(null);
					return;
				}
				setGame(fetched);
				setSavePath("");
				try {
					const found = await savedataService.scanCandidates(
						pendingPrompt.gameId,
						pendingPrompt.sessionStartTime,
					);
					if (!cancelled) {
						setCandidates(found);
					}
				} catch (error) {
					console.warn("扫描候选存档路径失败:", error);
				} finally {
					if (!cancelled) {
						setScanning(false);
					}
				}
			})
			.catch((error) => {
				console.error("获取游戏信息失败:", error);
				if (!cancelled) {
					setScanning(false);
					setPendingPrompt(null);
				}
			});
		return () => {
			cancelled = true;
		};
	}, [pendingPrompt, setPendingPrompt]);

	const handleClose = () => {
		if (saving) return;
		setPendingPrompt(null);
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
			setPendingPrompt(null);
		} catch (error) {
			snackbar.error(
				`${t("components.SavePathPrompt.saveFailed", "存档路径保存失败")}: ${getUserErrorMessage(error, t)}`,
			);
		} finally {
			setSaving(false);
		}
	};

	const displayName = resolvePromptGameName(game);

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

				{scanning ? (
					<Box className="mb-3 flex items-center gap-2 text-sm opacity-80">
						<CircularProgress size={16} />
						<span>
							{t(
								"components.SavePathPrompt.scanning",
								"正在筛选本次运行修改过的疑似存档路径…",
							)}
						</span>
					</Box>
				) : candidates.length > 0 ? (
					<Box className="mb-3">
						<Typography
							variant="caption"
							color="text.secondary"
							className="mb-1 block"
						>
							{t(
								"components.SavePathPrompt.candidatesTitle",
								"检测到以下疑似存档路径（点击填入）：",
							)}
						</Typography>
						<List
							dense
							disablePadding
							className="max-h-48 overflow-y-auto rounded border border-white/10"
						>
							{candidates.map((candidate) => (
								<ListItemButton
									key={candidate.resolved_path}
									selected={savePath.trim() === candidate.path}
									onClick={() => setSavePath(candidate.path)}
								>
									<ListItemText
										primary={candidate.path}
										secondary={
											candidate.match_source === "engine_match"
												? t(
														"components.SavePathPrompt.engineMatchMeta",
														"引擎特征匹配 · {{files}}",
														{
															files: candidate.sample_files.join(", "),
														},
													)
												: t(
														"components.SavePathPrompt.candidateMeta",
														"变更 {{count}} 个文件 · {{files}}",
														{
															count: candidate.changed_file_count,
															files: candidate.sample_files.join(", "),
														},
													)
										}
										primaryTypographyProps={{
											className: "truncate text-sm",
										}}
										secondaryTypographyProps={{
											className: "truncate text-xs",
										}}
									/>
								</ListItemButton>
							))}
						</List>
					</Box>
				) : (
					<Typography
						variant="caption"
						color="text.secondary"
						className="mb-3 block"
					>
						{t(
							"components.SavePathPrompt.noCandidates",
							"未自动检测到明显的存档写入路径，请手动选择。",
						)}
					</Typography>
				)}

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
