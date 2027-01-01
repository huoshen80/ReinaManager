import AutoFixHighIcon from "@mui/icons-material/AutoFixHigh";
import BackupIcon from "@mui/icons-material/Backup";
import ClearIcon from "@mui/icons-material/Clear";
import DeleteIcon from "@mui/icons-material/Delete";
import FolderOpenIcon from "@mui/icons-material/FolderOpen";
import InsertDriveFileOutlinedIcon from "@mui/icons-material/InsertDriveFileOutlined";
import RestoreIcon from "@mui/icons-material/Restore";
import SaveIcon from "@mui/icons-material/Save";
import {
	Box,
	Button,
	Card,
	CardContent,
	CircularProgress,
	Divider,
	FormControlLabel,
	IconButton,
	InputAdornment,
	List,
	ListItem,
	ListItemText,
	Stack,
	Switch,
	TextField,
	Tooltip,
	Typography,
} from "@mui/material";
import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { AlertConfirmBox } from "@/components/AlertBox";
import { PathInput } from "@/components/PathInput";
import { SelectedGameGuard } from "@/components/SelectedGameGuard";
import { useUpdateGame } from "@/hooks/queries/useGames";
import { useSaveDataResources } from "@/hooks/queries/useSavedata";
import { snackbar } from "@/providers/snackBar";
import {
	openGameBackupFolder,
	openGameSaveDataFolder,
	pickFoldedSaveDataDirectory,
	pickFoldedSaveDataFile,
} from "@/services/fs/savedataBackup";
import { savedataService } from "@/services/invoke";
import { useStore } from "@/store/appStore";
import type { GameData, SavedataRecord } from "@/types";
import { getUserErrorMessage } from "@/utils/errors";
import { formatFileSize } from "@/utils/fileSize";

/** 格式化时间戳 */
const formatDate = (timestamp: number): string => {
	return new Date(timestamp * 1000).toLocaleString();
};

const isRootedV2Backup = (fileName: string): boolean =>
	fileName.startsWith("savedata_v2_") && fileName.endsWith(".7z");

interface SaveDataContentProps {
	selectedGame: GameData;
	gameId: number;
}

/**
 * SaveData 组件
 * 游戏存档页面
 */
export const SaveData: React.FC = () => {
	return (
		<SelectedGameGuard>
			{(selectedGame) => (
				<SaveDataContent selectedGame={selectedGame} gameId={selectedGame.id} />
			)}
		</SelectedGameGuard>
	);
};

function SaveDataContent({ selectedGame, gameId }: SaveDataContentProps) {
	const updateGameMutation = useUpdateGame();
	const { t } = useTranslation();
	const globalAutoBackupOnGameExit = useStore(
		(s) => s.autoBackupSavedataOnGameExit,
	);
	const originalAutoSaveEnabled = selectedGame.autosave === 1;
	const originalSaveDataPath = selectedGame.savepath || "";
	const originalMaxBackups = selectedGame.maxbackups ?? 20;
	const hasSavedGameSavePath = Boolean(originalSaveDataPath);

	// React Query hooks
	const {
		backupList,
		createBackupMutation,
		deleteBackupMutation,
		deleteBackupRecordMutation,
		restoreBackupMutation,
	} = useSaveDataResources(gameId);

	// 备份设置 - 本地状态（统一保存）
	const [saveDataPath, setSaveDataPath] = useState("");
	const [autoSaveEnabled, setAutoSaveEnabled] = useState(false);
	const [maxBackups, setMaxBackups] = useState(20);
	const [isDetecting, setIsDetecting] = useState(false);

	// 对话框状态
	const [deleteDialogOpen, setDeleteDialogOpen] = useState(false);
	const [backupToDelete, setBackupToDelete] = useState<SavedataRecord | null>(
		null,
	);
	const [recordCleanupDialogOpen, setRecordCleanupDialogOpen] = useState(false);
	const [backupToCleanup, setBackupToCleanup] = useState<SavedataRecord | null>(
		null,
	);
	const [recordCleanupStatus, setRecordCleanupStatus] = useState<
		"missing_file" | "file_inaccessible" | null
	>(null);
	const [restoreDialogOpen, setRestoreDialogOpen] = useState(false);
	const [backupToRestore, setBackupToRestore] = useState<SavedataRecord | null>(
		null,
	);

	// 从 selectedGame 同步设置状态
	useEffect(() => {
		setAutoSaveEnabled(originalAutoSaveEnabled);
		setSaveDataPath(originalSaveDataPath);
		setMaxBackups(originalMaxBackups);
	}, [originalAutoSaveEnabled, originalMaxBackups, originalSaveDataPath]);

	// 检测是否有未保存的更改
	const hasUnsavedChanges = useMemo(
		() =>
			autoSaveEnabled !== originalAutoSaveEnabled ||
			saveDataPath !== originalSaveDataPath ||
			maxBackups !== originalMaxBackups,
		[
			autoSaveEnabled,
			maxBackups,
			originalAutoSaveEnabled,
			originalMaxBackups,
			originalSaveDataPath,
			saveDataPath,
		],
	);

	const isSaving = updateGameMutation.isPending;

	// 统一保存备份设置
	const handleSaveSettings = async () => {
		if (maxBackups < 1) {
			snackbar.error(
				t("pages.Detail.Backup.invalidMaxBackups", "最大备份数量必须大于0"),
			);
			return;
		}

		try {
			const clearsavePath = saveDataPath.trim();
			const autosaveValue = clearsavePath ? (autoSaveEnabled ? 1 : 0) : 0;
			// 如果路径被清空，强制关闭自动备份，避免界面状态与保存结果不一致
			setAutoSaveEnabled(autosaveValue === 1);
			await updateGameMutation.mutateAsync({
				gameId,
				updates: {
					savepath: clearsavePath,
					autosave: autosaveValue,
					maxbackups: maxBackups,
				},
			});
			snackbar.success(
				t("pages.Detail.Backup.settingsSaved", "备份设置保存成功"),
			);
		} catch (error) {
			snackbar.error(
				`${t("pages.Detail.Backup.settingsSaveFailed", "备份设置保存失败")}: ${getUserErrorMessage(error, t)}`,
			);
		}
	};

	// 选择存档文件夹
	const handleSelectSaveDataPath = async () => {
		const folded = await pickFoldedSaveDataDirectory(selectedGame.localpath);
		if (folded) {
			setSaveDataPath(folded);
		}
	};

	// 选择单个存档文件，不限制扩展名
	const handleSelectSaveDataFilePath = async () => {
		const folded = await pickFoldedSaveDataFile(selectedGame.localpath);
		if (folded) {
			setSaveDataPath(folded);
		}
	};

	const handleDetectSaveDataPath = async () => {
		setIsDetecting(true);
		try {
			const candidates = await savedataService.scanCandidates(gameId, 0);
			if (candidates.length === 0) {
				snackbar.info(
					t(
						"pages.Detail.Backup.detectSavePathNotFound",
						"未通过引擎特征检测到存档路径，请手动选择或运行游戏后检测",
					),
				);
				return;
			}
			setSaveDataPath(candidates[0].path);
			snackbar.success(
				t(
					"pages.Detail.Backup.detectSavePathFound",
					"已检测到存档路径：{{path}}",
					{ path: candidates[0].path },
				),
			);
		} catch (error) {
			snackbar.error(getUserErrorMessage(error, t));
		} finally {
			setIsDetecting(false);
		}
	};

	// 创建备份
	const handleCreateBackup = async () => {
		if (!hasSavedGameSavePath) {
			snackbar.error(t("pages.Detail.Backup.pathRequired", "请先选择存档路径"));
			return;
		}

		try {
			const backupInfo = await createBackupMutation.mutateAsync({
				gameId,
				savePath: originalSaveDataPath,
			});
			if (backupInfo.skipped) {
				snackbar.info(
					t(
						"pages.Detail.Backup.backupSkippedNoChanges",
						"存档内容无变化，已跳过备份",
					),
				);
			} else {
				snackbar.success(
					t("pages.Detail.Backup.backupSuccess", "备份创建成功"),
				);
			}
		} catch (error) {
			snackbar.error(
				`${t("pages.Detail.Backup.backupFailed", "备份失败")}: ${getUserErrorMessage(error, t)}`,
			);
		}
	};

	// 打开备份文件夹
	const handleOpenBackupFolder = async () => {
		try {
			await openGameBackupFolder(gameId);
		} catch (error) {
			snackbar.error(
				`${t("pages.Detail.Backup.openBackupFolderFailed", "打开备份文件夹失败")}: ${getUserErrorMessage(error, t)}`,
			);
		}
	};

	// 打开存档文件夹
	const handleOpenSaveDataFolder = async () => {
		if (!hasSavedGameSavePath) {
			snackbar.error(t("pages.Detail.Backup.pathRequired", "请先选择存档路径"));
			return;
		}

		try {
			await openGameSaveDataFolder(
				originalSaveDataPath,
				selectedGame.localpath,
			);
		} catch (error) {
			snackbar.error(
				`${t("pages.Detail.Backup.openSaveDataFolderFailed", "打开存档位置失败")}: ${getUserErrorMessage(error, t)}`,
			);
		}
	};

	// 打开删除确认对话框
	const handleDeleteClick = (backup: SavedataRecord) => {
		setBackupToDelete(backup);
		setDeleteDialogOpen(true);
	};

	// 删除备份
	const handleDeleteBackup = async () => {
		if (!backupToDelete) return;
		const backup = backupToDelete;
		try {
			const result = await deleteBackupMutation.mutateAsync({
				gameId,
				backup,
			});
			if (result.status === "deleted") {
				snackbar.success(
					t("pages.Detail.Backup.deleteSuccess", "备份删除成功"),
				);
			} else {
				setBackupToCleanup(backup);
				setRecordCleanupStatus(result.status);
				setRecordCleanupDialogOpen(true);
			}
		} catch (error) {
			snackbar.error(
				`${t("pages.Detail.Backup.deleteFailed", "删除失败")}: ${getUserErrorMessage(error, t)}`,
			);
		} finally {
			setDeleteDialogOpen(false);
			setBackupToDelete(null);
		}
	};

	const handleCleanupBackupRecord = async () => {
		if (!backupToCleanup) return;
		try {
			await deleteBackupRecordMutation.mutateAsync({
				gameId,
				backup: backupToCleanup,
			});
			snackbar.success(
				t("pages.Detail.Backup.recordCleanupSuccess", "备份记录已清除"),
			);
			setRecordCleanupDialogOpen(false);
			setBackupToCleanup(null);
			setRecordCleanupStatus(null);
		} catch (error) {
			snackbar.error(
				`${t("pages.Detail.Backup.recordCleanupFailed", "清除备份记录失败")}: ${getUserErrorMessage(error, t)}`,
			);
		}
	};

	const closeRecordCleanupDialog = (open: boolean) => {
		setRecordCleanupDialogOpen(open);
		if (!open) {
			setBackupToCleanup(null);
			setRecordCleanupStatus(null);
		}
	};

	// 打开恢复确认对话框
	const handleRestoreClick = (backup: SavedataRecord) => {
		if (!hasSavedGameSavePath) {
			snackbar.error(t("pages.Detail.Backup.pathRequired", "请先选择存档路径"));
			return;
		}
		setBackupToRestore(backup);
		setRestoreDialogOpen(true);
	};

	// 确认恢复备份
	const handleConfirmRestore = async () => {
		if (!backupToRestore || !hasSavedGameSavePath) return;
		try {
			const restoreResult = await restoreBackupMutation.mutateAsync({
				backup: backupToRestore,
				savePath: originalSaveDataPath,
			});
			if (restoreResult.restored_to_alternate) {
				snackbar.warning(
					t(
						"pages.Detail.Backup.alternateRestoreWarning",
						"备份名称与当前存档路径不一致。为避免覆盖错误路径，备份已恢复至：{{restoredPath}}。当前配置仍为：{{configuredPath}}，请检查。",
						{
							restoredPath: restoreResult.restored_path,
							configuredPath: originalSaveDataPath,
						},
					),
				);
			} else {
				snackbar.success(
					`${t("pages.Detail.Backup.restoreSuccess", "存档恢复成功")}: ${restoreResult.restored_path}`,
				);
			}
			if (restoreResult.cleanup_warning) {
				snackbar.warning(
					`${t("pages.Detail.Backup.cleanupWarning", "备份清理提示")}: ${restoreResult.cleanup_warning}`,
				);
			}
			setRestoreDialogOpen(false);
			setBackupToRestore(null);
		} catch (error) {
			snackbar.error(
				`${t("pages.Detail.Backup.restoreFailed", "恢复失败")}: ${getUserErrorMessage(error, t)}`,
			);
		}
	};

	return (
		<Box>
			<Stack spacing={4}>
				{/* 备份设置 */}
				<Card>
					<CardContent>
						<Typography variant="h6" gutterBottom>
							{t("pages.Detail.Backup.settings", "备份设置")}
						</Typography>

						<Stack spacing={2}>
							{/* 自动备份开关和最大备份数量 */}
							<Box sx={{ display: "flex", alignItems: "center", gap: 2 }}>
								<Tooltip
									title={
										saveDataPath && globalAutoBackupOnGameExit
											? t(
													"pages.Detail.Backup.controlledByGlobalAutoSave",
													"已由全局设置统一开启",
												)
											: ""
									}
								>
									<FormControlLabel
										control={
											<Switch
												checked={
													Boolean(saveDataPath) &&
													(globalAutoBackupOnGameExit || autoSaveEnabled)
												}
												onChange={(e) => setAutoSaveEnabled(e.target.checked)}
												disabled={!saveDataPath || globalAutoBackupOnGameExit}
											/>
										}
										label={t("pages.Detail.Backup.autoSave", "自动备份")}
									/>
								</Tooltip>

								<TextField
									label={t("pages.Detail.Backup.maxBackups", "最大备份数量")}
									type="number"
									variant="outlined"
									size="small"
									value={maxBackups}
									onChange={(e) => {
										const value = Number.parseInt(e.target.value, 10);
										if (!Number.isNaN(value) && value > 0) {
											setMaxBackups(value);
										}
									}}
									disabled={isSaving}
								/>
							</Box>

							<Divider />

							{/* 存档路径设置 */}
							<Typography variant="subtitle2" color="textSecondary">
								{t("pages.Detail.Backup.savePathSettings", "存档路径")}
							</Typography>

							<PathInput
								pathType="file-or-directory"
								gameDir={selectedGame.localpath}
								fullWidth
								value={saveDataPath}
								onChange={setSaveDataPath}
								disabled={isSaving}
								placeholder={t(
									"pages.Detail.Backup.selectSaveDataPath",
									"请选择存档文件或文件夹",
								)}
								endAdornment={
									<InputAdornment position="end">
										<Stack direction="row" spacing={0.25}>
											<Tooltip
												title={t(
													"pages.Detail.Backup.detectSavePath",
													"自动检测存档路径",
												)}
											>
												<span>
													<IconButton
														onClick={() => void handleDetectSaveDataPath()}
														disabled={isSaving || isDetecting}
														aria-label={t(
															"pages.Detail.Backup.detectSavePath",
															"自动检测存档路径",
														)}
														edge="end"
														size="small"
													>
														{isDetecting ? (
															<CircularProgress size={16} />
														) : (
															<AutoFixHighIcon />
														)}
													</IconButton>
												</span>
											</Tooltip>
											<Tooltip
												title={t(
													"pages.Detail.Backup.selectSaveDataDirectory",
													"选择存档文件夹",
												)}
											>
												<IconButton
													onClick={handleSelectSaveDataPath}
													disabled={isSaving}
													aria-label={t(
														"pages.Detail.Backup.selectSaveDataDirectory",
														"选择存档文件夹",
													)}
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
													onClick={handleSelectSaveDataFilePath}
													disabled={isSaving}
													aria-label={t(
														"pages.Detail.Backup.selectSaveDataFile",
														"选择存档文件",
													)}
													edge="end"
													size="small"
												>
													<InsertDriveFileOutlinedIcon />
												</IconButton>
											</Tooltip>
											<Tooltip
												title={t(
													"pages.Detail.Backup.clearSaveDataPath",
													"清除存档路径",
												)}
											>
												<IconButton
													onClick={() => setSaveDataPath("")}
													disabled={isSaving || !saveDataPath}
													aria-label={t(
														"pages.Detail.Backup.clearSaveDataPath",
														"清除存档路径",
													)}
													edge="end"
													size="small"
												>
													<ClearIcon />
												</IconButton>
											</Tooltip>
										</Stack>
									</InputAdornment>
								}
							/>

							<Divider />

							{/* 统一保存按钮 */}
							<Button
								variant="contained"
								onClick={handleSaveSettings}
								disabled={isSaving || !hasUnsavedChanges}
								startIcon={
									isSaving ? <CircularProgress size={16} /> : <SaveIcon />
								}
							>
								{isSaving
									? t("pages.Detail.Backup.saving", "保存中...")
									: t("pages.Detail.Backup.saveSettings", "保存备份设置")}
							</Button>
						</Stack>
					</CardContent>
				</Card>

				{/* 手动备份操作 */}
				<Card>
					<CardContent>
						<Typography variant="h6" gutterBottom>
							{t("pages.Detail.Backup.manualBackup", "手动备份")}
						</Typography>

						{/* 创建备份按钮 */}
						<Stack spacing={2}>
							<Button
								variant="contained"
								color="primary"
								size="large"
								fullWidth
								onClick={handleCreateBackup}
								disabled={
									createBackupMutation.isPending || !hasSavedGameSavePath
								}
								startIcon={
									createBackupMutation.isPending ? (
										<CircularProgress size={20} color="inherit" />
									) : (
										<BackupIcon />
									)
								}
							>
								{createBackupMutation.isPending
									? t("pages.Detail.Backup.creating", "正在创建备份...")
									: t("pages.Detail.Backup.createBackup", "创建备份")}
							</Button>

							{/* 打开文件夹按钮 */}
							<Stack direction="row" spacing={1}>
								<Button
									variant="outlined"
									size="medium"
									onClick={handleOpenBackupFolder}
									startIcon={<FolderOpenIcon />}
									sx={{ flex: 1 }}
								>
									{t("pages.Detail.Backup.openBackupFolder", "打开备份文件夹")}
								</Button>

								<Button
									variant="outlined"
									size="medium"
									onClick={handleOpenSaveDataFolder}
									disabled={!hasSavedGameSavePath}
									startIcon={<FolderOpenIcon />}
									sx={{ flex: 1 }}
								>
									{t("pages.Detail.Backup.openSaveDataFolder", "打开存档位置")}
								</Button>
							</Stack>
						</Stack>
					</CardContent>
				</Card>

				{/* 备份列表 */}
				<Card>
					<CardContent>
						<Typography variant="h6" gutterBottom>
							{t("pages.Detail.Backup.backupHistory", "备份历史")}
						</Typography>

						{backupList.length === 0 ? (
							<Typography color="textSecondary" component="div">
								{t("pages.Detail.Backup.noBackups", "暂无备份记录")}
							</Typography>
						) : (
							<List>
								{backupList.map((backup) => (
									<ListItem
										key={backup.id}
										divider
										secondaryAction={
											<>
												<Tooltip
													title={
														!hasSavedGameSavePath
															? t(
																	"pages.Detail.Backup.setPathForRestore",
																	"请先设置存档路径以恢复备份",
																)
															: t(
																	"pages.Detail.Backup.restoreBackup",
																	"恢复备份",
																)
													}
												>
													<span>
														<IconButton
															edge="end"
															onClick={() => handleRestoreClick(backup)}
															disabled={
																createBackupMutation.isPending ||
																restoreBackupMutation.isPending ||
																!hasSavedGameSavePath
															}
															color="primary"
															sx={{ mr: 1 }}
														>
															{restoreBackupMutation.isPending &&
															restoreBackupMutation.variables?.backup.id ===
																backup.id ? (
																<CircularProgress size={24} />
															) : (
																<RestoreIcon />
															)}
														</IconButton>
													</span>
												</Tooltip>
												<IconButton
													edge="end"
													onClick={() => handleDeleteClick(backup)}
													disabled={
														createBackupMutation.isPending ||
														restoreBackupMutation.isPending ||
														deleteBackupMutation.isPending ||
														deleteBackupRecordMutation.isPending
													}
													color="error"
												>
													{deleteBackupMutation.isPending ||
													deleteBackupRecordMutation.isPending ? (
														<CircularProgress size={24} color="error" />
													) : (
														<DeleteIcon />
													)}
												</IconButton>
											</>
										}
									>
										<ListItemText
											primary={backup.file}
											secondary={
												<>
													<Typography
														variant="body2"
														color="textSecondary"
														component="span"
													>
														{isRootedV2Backup(backup.file)
															? t(
																	"pages.Detail.Backup.rootedV2Backup",
																	"新版存档备份",
																)
															: t(
																	"pages.Detail.Backup.legacyDirectoryBackup",
																	"旧版目录备份",
																)}
													</Typography>
													<br />
													<Typography
														variant="body2"
														color="textSecondary"
														component="span"
													>
														{t("pages.Detail.Backup.backupTime", "备份时间")}:{" "}
														{formatDate(backup.backup_time)}
													</Typography>
													<br />
													<Typography
														variant="body2"
														color="textSecondary"
														component="span"
													>
														{t("pages.Detail.Backup.fileSize", "文件大小")}:{" "}
														{formatFileSize(backup.file_size)}
													</Typography>
												</>
											}
										/>
									</ListItem>
								))}
							</List>
						)}
					</CardContent>
				</Card>
			</Stack>

			{/* 删除确认对话框 */}
			<AlertConfirmBox
				open={deleteDialogOpen}
				setOpen={setDeleteDialogOpen}
				onConfirm={handleDeleteBackup}
				isLoading={deleteBackupMutation.isPending}
				title={t("components.AlertBox.deleteBackupTitle", "删除备份")}
				message={
					backupToDelete
						? `${t("pages.Detail.Backup.confirmDelete", "确定要删除备份")} "${backupToDelete.file}" ${t("pages.Detail.Backup.confirmDeleteSuffix", "吗？此操作不可撤销。")}`
						: undefined
				}
			/>

			<AlertConfirmBox
				open={recordCleanupDialogOpen}
				setOpen={closeRecordCleanupDialog}
				onConfirm={handleCleanupBackupRecord}
				isLoading={deleteBackupRecordMutation.isPending}
				title={t("pages.Detail.Backup.recordCleanupTitle", "清除备份记录")}
				message={
					backupToCleanup
						? recordCleanupStatus === "missing_file"
							? `${t("pages.Detail.Backup.missingFileCleanupMessage", "备份文件不存在。是否只清除数据库记录？")} "${backupToCleanup.file}"`
							: `${t("pages.Detail.Backup.inaccessibleFileCleanupMessage", "备份文件无法访问或删除，可能仍然存在。是否仍只清除数据库记录？")} "${backupToCleanup.file}"`
						: undefined
				}
				confirmText={t("pages.Detail.Backup.clearRecord", "只清除记录")}
				confirmColor="warning"
			/>

			{/* 恢复确认对话框 */}
			<AlertConfirmBox
				open={restoreDialogOpen}
				setOpen={setRestoreDialogOpen}
				onConfirm={handleConfirmRestore}
				isLoading={restoreBackupMutation.isPending}
				title={t("pages.Detail.Backup.restoreBackupTitle", "恢复存档")}
				message={
					backupToRestore
						? `${t("pages.Detail.Backup.confirmRestore", "确定要恢复备份")} "${backupToRestore.file}"${t("pages.Detail.Backup.confirmRestoreSuffix", " 吗？这将覆盖当前存档，建议在恢复前先创建新备份。")}`
						: undefined
				}
				confirmText={t("pages.Detail.Backup.confirmRestoreButton", "恢复")}
				confirmColor="warning"
			/>
		</Box>
	);
}
