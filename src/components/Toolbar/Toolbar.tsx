/**
 * @file Toolbar 组件与工具函数
 * @description 提供应用主界面顶部工具栏、按钮组、弹窗控制等功能，支持添加、排序、筛选、启动、删除、编辑、外链等操作，适配不同页面，集成国际化
 * @module src/components/Toolbar/index
 * @author ReinaManager
 * @copyright AGPL-3.0
 *
 * 主要导出：
 * - Toolbars：主工具栏组件
 * - Buttongroup：按钮组组件（根据页面类型切换）
 * - Group：分组选择组件
 * - useModal：通用弹窗控制 Hook
 * - ToLibraries：返回游戏库按钮
 * - DeleteModal：删除游戏弹窗
 *
 * 依赖：
 * - @mui/material
 * - @mui/icons-material
 * - @toolpad/core/DashboardLayout
 * - @/components/AddModal
 * - @/components/FilterSortModal
 * - @/components/LaunchModal
 * - @/components/AlertBox
 * - @/store
 * - @/utils
 * - react-router
 * - react-i18next
 * - @tauri-apps/api/core
 */

import AddIcon from "@mui/icons-material/Add";
import BrightnessAutoIcon from "@mui/icons-material/BrightnessAuto";
import CloseIcon from "@mui/icons-material/Close";
import DarkModeIcon from "@mui/icons-material/DarkMode";
import DeleteIcon from "@mui/icons-material/Delete";
import FolderOpenIcon from "@mui/icons-material/FolderOpen";
import LightModeIcon from "@mui/icons-material/LightMode";
import MoreVertIcon from "@mui/icons-material/MoreVert";
import OpenInFullIcon from "@mui/icons-material/OpenInFull";
import TurnRightIcon from "@mui/icons-material/TurnRight";
import Box from "@mui/material/Box";
import Button from "@mui/material/Button";
import IconButton from "@mui/material/IconButton";
import ListItemIcon from "@mui/material/ListItemIcon";
import ListItemText from "@mui/material/ListItemText";
import Menu from "@mui/material/Menu";
import MenuItem from "@mui/material/MenuItem";
import Stack from "@mui/material/Stack";
import Switch from "@mui/material/Switch";
import { useColorScheme } from "@mui/material/styles";
import Tooltip from "@mui/material/Tooltip";
import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open as openurl } from "@tauri-apps/plugin-shell";
import type { MouseEvent } from "react";
import { useContext, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useLocation, useNavigate } from "react-router-dom";
import { AlertConfirmBox } from "@/components/AlertBox";
import { FilterSortModal } from "@/components/FilterSortModal";
import { LaunchModal } from "@/components/LaunchModal";
import { PlayStatusSubmenu } from "@/components/RightMenu/PlayStatusSubmenu";
import { SelectedGameGuard } from "@/components/SelectedGameGuard";
import {
	ToolIntegrationModal,
	type ToolKind,
	type ToolPaths,
} from "@/components/ToolIntegrationModal";
import { useProxyImageUrlResolver } from "@/hooks/common/useProxyImageUrlResolver";
import { useGameById } from "@/hooks/features/games/useGameFacade";
import { useGameStatusActions } from "@/hooks/features/games/useGameStatusActions";
import { useDeleteGame, useUpdateGame } from "@/hooks/queries/useGames";
import { useAllSettings } from "@/hooks/queries/useSettings";
import { getRuntimeSourceAdapter, REGISTERED_SOURCE_KEYS } from "@/metadata";
import { getSourceIdFromDisplay } from "@/metadata/sourceRecord";
import { GameDeletionContext } from "@/providers/GameDeletionProvider";
import { snackbar } from "@/providers/snackBar";
import { handleOpenFolder } from "@/services/fs/fileDialog";
import { useStore } from "@/store/appStore";
import type { GameData, SourceType } from "@/types";
import type { PlayStatus } from "@/types/collection";
import type { GameId } from "@/types/identity";
import { isWindowsPlatform } from "@/utils/tauriProtocol";
import { CollectionToolbar } from "./Collection";

type ThemeMode = "light" | "dark" | "system";

let lastAppliedWindowTheme: ThemeMode | null = null;

const SourceLinkIcon = ({ source }: { source: SourceType }) => {
	const [failedUrl, setFailedUrl] = useState<string>();
	const resolveImageUrl = useProxyImageUrlResolver();
	const adapter = getRuntimeSourceAdapter(source);
	const imageUrl = resolveImageUrl(adapter.iconUrl);

	if (failedUrl === imageUrl) {
		return <CloseIcon fontSize="small" sx={{ color: "error.main" }} />;
	}

	return (
		<Box
			component="img"
			src={imageUrl}
			alt={`${adapter.label} favicon`}
			onError={() => setFailedUrl(imageUrl)}
			sx={{
				width: 16,
				height: 16,
				margin: "2px",
				borderRadius: "4px",
				objectFit: "contain",
			}}
		/>
	);
};

/**
 * 主题切换组件（亮色 / 暗色 / 跟随系统）
 */
const ThemeSwitcher = () => {
	const { t } = useTranslation();
	const { mode, setMode, systemMode, allColorSchemes } = useColorScheme();
	const [anchorEl, setAnchorEl] = useState<null | HTMLElement>(null);
	const menuOpen = Boolean(anchorEl);

	const currentMode = (mode ?? "system") as ThemeMode;
	const resolvedMode = useMemo<"light" | "dark">(() => {
		if (currentMode === "system") return systemMode ?? "light";
		return currentMode;
	}, [currentMode, systemMode]);
	const isDualTheme = allColorSchemes.length > 1;

	useEffect(() => {
		if (!isTauri()) return;
		if (lastAppliedWindowTheme === currentMode) return;

		lastAppliedWindowTheme = currentMode;
		void getCurrentWindow()
			.setTheme(currentMode === "system" ? null : currentMode)
			.catch((error) => {
				lastAppliedWindowTheme = null;
				console.warn("更新窗口主题失败:", error);
			});
	}, [currentMode]);

	const handleOpenMenu = (event: MouseEvent<HTMLButtonElement>) => {
		setAnchorEl(event.currentTarget);
	};

	const handleCloseMenu = () => {
		setAnchorEl(null);
	};

	const handleSelectMode = async (nextMode: ThemeMode) => {
		setMode(nextMode);
		handleCloseMenu();
	};

	const currentIcon =
		currentMode === "system" ? (
			<BrightnessAutoIcon />
		) : resolvedMode === "dark" ? (
			<DarkModeIcon />
		) : (
			<LightModeIcon />
		);

	if (!isDualTheme) return null;

	return (
		<>
			<Tooltip title={t("components.Toolbar.theme", "主题")} enterDelay={1000}>
				<IconButton
					aria-label={t("components.Toolbar.theme", "主题")}
					onClick={handleOpenMenu}
					color="primary"
					size="small"
				>
					{currentIcon}
				</IconButton>
			</Tooltip>
			<Menu
				anchorEl={anchorEl}
				open={menuOpen}
				onClose={handleCloseMenu}
				transitionDuration={0}
			>
				<MenuItem
					selected={currentMode === "light"}
					onClick={() => handleSelectMode("light")}
				>
					<ListItemIcon>
						<LightModeIcon fontSize="small" />
					</ListItemIcon>
					<ListItemText>
						{t("components.Toolbar.themeLight", "浅色")}
					</ListItemText>
				</MenuItem>
				<MenuItem
					selected={currentMode === "dark"}
					onClick={() => handleSelectMode("dark")}
				>
					<ListItemIcon>
						<DarkModeIcon fontSize="small" />
					</ListItemIcon>
					<ListItemText>
						{t("components.Toolbar.themeDark", "深色")}
					</ListItemText>
				</MenuItem>
				<MenuItem
					selected={currentMode === "system"}
					onClick={() => handleSelectMode("system")}
				>
					<ListItemIcon>
						<BrightnessAutoIcon fontSize="small" />
					</ListItemIcon>
					<ListItemText>
						{t("components.Toolbar.themeSystem", "跟随系统")}
					</ListItemText>
				</MenuItem>
			</Menu>
		</>
	);
};

/**
 * 按钮组属性类型
 */
interface ButtonGroupProps {
	isLibraries: boolean;
	isDetail: boolean;
	isCollection: boolean;
}

/**
 * 通用弹窗控制 Hook
 * 用于管理弹窗的打开与关闭，并自动处理焦点恢复。
 *
 * @returns {object} 弹窗状态与控制方法
 */
export const useModal = () => {
	const [isopen, setisopen] = useState(false);
	const previousFocus = useRef<HTMLElement | null>(null);

	const handleOpen = () => {
		// 记录当前聚焦元素
		previousFocus.current = document.activeElement as HTMLElement;
		setisopen(true);
	};

	const handleClose = () => {
		setisopen(false);
		// 弹窗关闭后恢复焦点
		if (previousFocus.current) {
			previousFocus.current.focus();
		}
	};
	return { isopen, handleOpen, handleClose };
};

/**
 * 打开游戏文件夹按钮
 * 订阅 allGames 确保当游戏 localpath 更新时按钮状态同步
 * @returns {JSX.Element}
 */
const OpenFolder = ({ selectedGame }: { selectedGame: GameData }) => {
	const { t } = useTranslation();
	const isDisabled = selectedGame.localpath == null;

	return (
		<Button
			startIcon={<FolderOpenIcon />}
			color="primary"
			variant="text"
			disabled={isDisabled}
			onClick={() => handleOpenFolder(selectedGame)}
		>
			{t("components.Toolbar.openGameFolder", "打开游戏目录")}
		</Button>
	);
};

/**
 * 删除游戏弹窗组件
 * @param {object} props
 * @param {number} props.id 游戏ID
 * @returns {JSX.Element}
 */
export const DeleteModal: React.FC<{ id: string }> = ({ id }) => {
	const { t } = useTranslation();
	const deletion = useContext(GameDeletionContext);
	const { selectedGame } = useGameById(id);
	const [openAlert, setOpenAlert] = useState(false);
	const [isDeleting, setIsDeleting] = useState(false);
	const deleteGameMutation = useDeleteGame();
	const navigate = useNavigate();

	/**
	 * 删除游戏操作
	 */
	const handleDeleteGame = async () => {
		if (isDeleting || !selectedGame) return;
		try {
			setIsDeleting(true);
			deletion?.setGame(selectedGame);
			await deleteGameMutation.mutateAsync(id);
			navigate(-1);
		} catch (error) {
			console.error("删除游戏失败:", error);
			deletion?.setGame(null);
			setIsDeleting(false);
			setOpenAlert(false);
		}
	};

	return (
		<>
			<Button
				startIcon={<DeleteIcon />}
				color="error"
				variant="text"
				disabled={isDeleting}
				onClick={() => setOpenAlert(true)}
			>
				{isDeleting
					? t("components.Toolbar.deleting", "删除中...")
					: t("components.Toolbar.deleteGame", "删除游戏")}
			</Button>
			<AlertConfirmBox
				open={openAlert}
				setOpen={setOpenAlert}
				onConfirm={handleDeleteGame}
				isLoading={isDeleting}
			/>
		</>
	);
};

/**
 * 详情页更多操作按钮（外链等）
 * @returns {JSX.Element}
 */
const MoreButton = ({ selectedGame }: { selectedGame: GameData }) => {
	const updateGameMutation = useUpdateGame();
	const { t } = useTranslation();
	const [anchorEl, setAnchorEl] = useState<null | HTMLElement>(null);
	const open = Boolean(anchorEl);
	const [toolIntegrationModalOpen, setToolIntegrationModalOpen] =
		useState(false);
	const [pendingEnable, setPendingEnable] = useState<{
		tool: ToolKind;
		gameId: GameId;
	} | null>(null);
	const { data: settings } = useAllSettings();
	const hasLePath = Boolean(settings?.le_path);
	const hasMagpiePath = Boolean(settings?.magpie_path);

	// 使用 Feature Facade 更新游戏状态
	const { updatePlayStatus } = useGameStatusActions();
	const gameId = selectedGame.id;

	const handleClick = (event: React.MouseEvent<HTMLButtonElement>) => {
		setAnchorEl(event.currentTarget);
	};

	const handleClose = () => {
		setAnchorEl(null);
	};
	const sourceLinks = REGISTERED_SOURCE_KEYS.flatMap((source) => {
		const adapter = getRuntimeSourceAdapter(source);
		const sourceId = getSourceIdFromDisplay(selectedGame, source);
		return sourceId
			? [
					{
						source,
						label: adapter.label,
						url: adapter.getExternalUrl(sourceId),
					},
				]
			: [];
	});

	/**
	 * 更新游戏状态
	 */
	const handlePlayStatusChange = (newStatus: PlayStatus) => {
		updatePlayStatus({ gameId, newStatus });
	};

	/**
	 * 切换LE转区启动状态
	 */
	const handleToggleLeLaunch = async () => {
		const nextEnabled = selectedGame.le_launch !== 1;

		if (nextEnabled && !hasLePath) {
			snackbar.warning(
				t(
					"components.Toolbar.lePathNotSet",
					"未设置LE转区软件路径，请先配置路径",
				),
			);
			setPendingEnable({ tool: "le", gameId });
			setToolIntegrationModalOpen(true);
			handleClose();
			return;
		}

		try {
			await updateGameMutation.mutateAsync({
				gameId,
				updates: { le_launch: nextEnabled ? 1 : 0 },
			});
		} catch (error) {
			console.error("更新LE转区启动状态失败:", error);
		}
	};

	/**
	 * 切换Magpie放大状态
	 */
	const handleToggleMagpie = async () => {
		const nextEnabled = selectedGame.magpie !== 1;

		if (nextEnabled && !hasMagpiePath) {
			snackbar.warning(
				t(
					"components.Toolbar.magpiePathNotSet",
					"未设置Magpie软件路径，请先配置路径",
				),
			);
			setPendingEnable({ tool: "magpie", gameId });
			setToolIntegrationModalOpen(true);
			handleClose();
			return;
		}

		try {
			await updateGameMutation.mutateAsync({
				gameId,
				updates: { magpie: nextEnabled ? 1 : 0 },
			});
		} catch (error) {
			console.error("更新Magpie放大状态失败:", error);
		}
	};

	const handleCloseToolIntegration = async (paths: ToolPaths) => {
		setToolIntegrationModalOpen(false);
		setPendingEnable(null);
		if (!pendingEnable || !paths[pendingEnable.tool]) return;
		try {
			await updateGameMutation.mutateAsync({
				gameId: pendingEnable.gameId,
				updates: {
					[pendingEnable.tool === "le" ? "le_launch" : "magpie"]: 1,
				},
			});
		} catch (error) {
			console.error("配置工具路径后更新游戏启动状态失败:", error);
		}
	};

	return (
		<>
			<Button
				startIcon={<MoreVertIcon />}
				color="inherit"
				variant="text"
				onClick={handleClick}
			>
				{t("components.Toolbar.more", "更多")}
			</Button>
			<Menu
				id="more-menu"
				anchorEl={anchorEl}
				open={open}
				onClose={handleClose}
				transitionDuration={0}
			>
				{sourceLinks.map((link) => (
					<MenuItem
						key={link.source}
						onClick={() => {
							void openurl(link.url);
							handleClose();
						}}
					>
						<ListItemIcon>
							<SourceLinkIcon source={link.source} />
						</ListItemIcon>
						<ListItemText>
							{t("components.Toolbar.sourceLink", "查看{{source}}页面", {
								source: link.label,
							})}
						</ListItemText>
					</MenuItem>
				))}
				{isWindowsPlatform && (
					<MenuItem onClick={handleToggleLeLaunch}>
						<ListItemIcon>
							<TurnRightIcon fontSize="small" />
						</ListItemIcon>
						<ListItemText>
							{t("components.Toolbar.leLaunch", "LE转区启动")}
						</ListItemText>
						<Switch checked={selectedGame.le_launch === 1} size="small" />
					</MenuItem>
				)}
				{isWindowsPlatform && (
					<MenuItem onClick={handleToggleMagpie}>
						<ListItemIcon>
							<OpenInFullIcon fontSize="small" />
						</ListItemIcon>
						<ListItemText>
							{t("components.Toolbar.magpieZoom", "Magpie放大")}
						</ListItemText>
						<Switch checked={selectedGame.magpie === 1} size="small" />
					</MenuItem>
				)}

				{/* 游戏状态切换 - 二级菜单 */}
				<PlayStatusSubmenu
					currentStatus={selectedGame.clear}
					onStatusChange={handlePlayStatusChange}
					iconSize="small"
					expandDirection="left"
				/>
			</Menu>

			{isWindowsPlatform && (
				<ToolIntegrationModal
					open={toolIntegrationModalOpen}
					focusTool={pendingEnable?.tool}
					onClose={(paths) => void handleCloseToolIntegration(paths)}
				/>
			)}
		</>
	);
};

/**
 * 顶部按钮组组件，根据页面类型切换显示内容
 * @param {ButtonGroupProps} props
 * @returns {JSX.Element}
 */
export const Buttongroup = ({
	isLibraries,
	isDetail,
	isCollection,
}: ButtonGroupProps) => {
	const { t } = useTranslation();
	const openAddModal = useStore((state) => state.openAddModal);
	const detailFallback = <ThemeSwitcher />;

	return (
		<>
			{isDetail && (
				<SelectedGameGuard
					fallback={detailFallback}
					loadingFallback={detailFallback}
					notFoundFallback={detailFallback}
				>
					{(selectedGame) => (
						<>
							<LaunchModal />
							<OpenFolder selectedGame={selectedGame} />
							<DeleteModal id={selectedGame.id} />
							<MoreButton selectedGame={selectedGame} />
							<ThemeSwitcher />
						</>
					)}
				</SelectedGameGuard>
			)}
			{isLibraries && (
				<>
					<LaunchModal />
					<Button onClick={() => openAddModal("")} startIcon={<AddIcon />}>
						{t("components.AddModal.addGame", "添加游戏")}
					</Button>
					<FilterSortModal />
					<ThemeSwitcher />
				</>
			)}
			{isCollection && (
				<>
					<CollectionToolbar />
					<ThemeSwitcher />
				</>
			)}
		</>
	);
};

/**
 * 主工具栏组件，根据路由自动切换按钮组
 * @returns {JSX.Element}
 */
export const Toolbars = () => {
	const path = useLocation().pathname;
	const isLibraries = path === "/libraries";
	const isDetail = path.startsWith("/libraries/") && path !== "/libraries/";
	const isCollection = path === "/collection";

	return (
		<Stack direction="row">
			<Buttongroup
				isLibraries={isLibraries}
				isDetail={isDetail}
				isCollection={isCollection}
			/>
			{!isLibraries && !isDetail && !isCollection && <ThemeSwitcher />}
		</Stack>
	);
};
