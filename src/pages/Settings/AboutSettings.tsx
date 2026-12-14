import BugReportIcon from "@mui/icons-material/BugReport";
import FavoriteIcon from "@mui/icons-material/Favorite";
import MenuBookIcon from "@mui/icons-material/MenuBook";
import UpdateIcon from "@mui/icons-material/Update";
import { Link, Typography } from "@mui/material";
import Box from "@mui/material/Box";
import Button from "@mui/material/Button";
import Stack from "@mui/material/Stack";
import pkg from "@pkg";
import { open as openurl } from "@tauri-apps/plugin-shell";
import type React from "react";
import { useTranslation } from "react-i18next";

const COMMUNITY_GROUP_NUMBER = "556984160";
const COMMUNITY_GROUP_URL = "https://qm.qq.com/q/lnCUkVjTpu";

export const AboutSection: React.FC = () => {
	const { t } = useTranslation();

	const openGitHub = () => {
		openurl("https://github.com/huoshen80/ReinaManager");
	};

	const openBlog = () => {
		openurl("https://huoshen80.top");
	};

	const openCommunity = () => {
		openurl(COMMUNITY_GROUP_URL);
	};

	return (
		<Box className="space-y-3">
			{/* 版本信息和更新按钮 */}
			<Stack direction="row" alignItems="center" spacing={2}>
				<Typography variant="body2">
					<strong>{t("pages.Settings.about.version", "版本")}: </strong>v
					{pkg.version}
				</Typography>
				<Button
					variant="outlined"
					startIcon={<UpdateIcon />}
					disabled
					size="small"
				>
					{t("pages.Settings.about.manualUpdate", "相册版手动更新")}
				</Button>
			</Stack>
			<Typography variant="body2" color="text.secondary">
				{t(
					"pages.Settings.about.manualUpdateHint",
					"此私人相册版不会安装官方更新。原作者发布新版本后，由维护者合并修改并重新构建。",
				)}
			</Typography>
			{/* 项目链接 */}
			<Typography variant="body2">
				<strong>{t("pages.Settings.about.github", "项目地址")}: </strong>
				<Link
					component="button"
					variant="body2"
					onClick={openGitHub}
					sx={{ textDecoration: "none" }}
				>
					https://github.com/huoshen80/ReinaManager
				</Link>
			</Typography>
			{/* 作者博客链接 */}
			<Typography variant="body2">
				<strong>{t("pages.Settings.about.blog", "作者博客")}: </strong>
				<Link
					component="button"
					variant="body2"
					onClick={openBlog}
					sx={{ textDecoration: "none" }}
				>
					https://huoshen80.top
				</Link>
			</Typography>
			<Typography variant="body2">
				<strong>{t("pages.Settings.about.community", "Reina 交流群")}: </strong>
				<Link
					href={COMMUNITY_GROUP_URL}
					variant="body2"
					underline="hover"
					className="select-text"
					draggable={false}
					onClick={(event) => {
						event.preventDefault();
						const selection = window.getSelection();
						// 拖选群号时保留复制操作，避免松开鼠标后触发加群。
						if (
							event.detail !== 0 &&
							selection &&
							!selection.isCollapsed &&
							selection.containsNode(event.currentTarget, true)
						) {
							return;
						}
						openCommunity();
					}}
				>
					{COMMUNITY_GROUP_NUMBER}
				</Link>
			</Typography>
			{/* 使用文档、问题反馈和赞助入口 */}
			<Stack direction="row" className="flex-wrap gap-4">
				<Button
					variant="outlined"
					startIcon={<MenuBookIcon />}
					onClick={() => openurl("https://reina.huoshen80.top")}
					size="small"
				>
					{t("pages.Settings.about.docs", "使用文档")}
				</Button>
				<Button
					variant="outlined"
					color="secondary"
					startIcon={<BugReportIcon />}
					onClick={() =>
						openurl(
							"https://github.com/huoshen80/ReinaManager/issues/new/choose",
						)
					}
					size="small"
				>
					{t("pages.Settings.about.feedback", "问题反馈")}
				</Button>
				<Button
					variant="outlined"
					color="error"
					startIcon={<FavoriteIcon />}
					onClick={() => openurl("https://huoshen80.top/233.html")}
					size="small"
				>
					{t("pages.Settings.about.sponsor", "赞助支持")}
				</Button>
			</Stack>
		</Box>
	);
};
