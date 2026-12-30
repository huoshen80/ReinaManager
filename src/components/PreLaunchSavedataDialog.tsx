import {
	Button,
	Dialog,
	DialogActions,
	DialogContent,
	DialogTitle,
	Typography,
} from "@mui/material";
import type { DialogProps } from "@toolpad/core/useDialogs";
import { useTranslation } from "react-i18next";
import type { PreLaunchSavedataCheckResult } from "@/services/invoke/savedataService";

export type PreLaunchSavedataAction = "restore" | "keep" | "cancel";

const formatCheckTime = (timestamp: number | null) =>
	timestamp ? new Date(timestamp * 1000).toLocaleString() : "-";

export function PreLaunchSavedataDialog({
	open,
	payload,
	onClose,
}: DialogProps<PreLaunchSavedataCheckResult, PreLaunchSavedataAction>) {
	const { t } = useTranslation();

	const message = (() => {
		if (payload.status === "local_missing") {
			return t(
				"components.LaunchModal.savedataCheck.localMissing",
				"本地存档目录不存在或为空，但检测到可用备份：{{file}}。",
				{ file: payload.backup_file ?? "" },
			);
		}
		if (payload.status === "local_older") {
			return t(
				"components.LaunchModal.savedataCheck.localOlder",
				"本地存档时间（{{localTime}}）早于备份存档时间（{{backupTime}}），是否先恢复备份？",
				{
					localTime: formatCheckTime(payload.local_mtime),
					backupTime: formatCheckTime(payload.backup_content_mtime),
				},
			);
		}
		return t(
			"components.LaunchModal.savedataCheck.unsyncedDiff",
			"本机尚无与最新备份（{{file}}）的同步记录，且本地存档内容与备份不同。本地时间：{{localTime}}，备份时间：{{backupTime}}。",
			{
				file: payload.backup_file ?? "",
				localTime: formatCheckTime(payload.local_mtime),
				backupTime: formatCheckTime(payload.backup_content_mtime),
			},
		);
	})();

	return (
		<Dialog
			open={open}
			onClose={() => void onClose("cancel")}
			maxWidth="sm"
			fullWidth
		>
			<DialogTitle>
				{t("components.LaunchModal.savedataCheck.title", "启动前存档检查")}
			</DialogTitle>
			<DialogContent>
				<Typography variant="body2" className="leading-relaxed">
					{message}
				</Typography>
				{payload.backup_file ? (
					<Typography
						variant="caption"
						color="text.secondary"
						className="mt-2 block"
					>
						{t(
							"components.LaunchModal.savedataCheck.backupFile",
							"备份文件：{{file}}",
							{ file: payload.backup_file },
						)}
					</Typography>
				) : null}
			</DialogContent>
			<DialogActions>
				<Button onClick={() => void onClose("cancel")}>
					{t("components.LaunchModal.savedataCheck.cancel", "取消")}
				</Button>
				<Button onClick={() => void onClose("keep")}>
					{t(
						"components.LaunchModal.savedataCheck.keepLocalAndLaunch",
						"保留本地并启动",
					)}
				</Button>
				<Button variant="contained" onClick={() => void onClose("restore")}>
					{t(
						"components.LaunchModal.savedataCheck.restoreAndLaunch",
						"恢复备份并启动",
					)}
				</Button>
			</DialogActions>
		</Dialog>
	);
}
