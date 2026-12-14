import AddPhotoAlternateRoundedIcon from "@mui/icons-material/AddPhotoAlternateRounded";
import ChevronLeftRoundedIcon from "@mui/icons-material/ChevronLeftRounded";
import ChevronRightRoundedIcon from "@mui/icons-material/ChevronRightRounded";
import CloseRoundedIcon from "@mui/icons-material/CloseRounded";
import CloudUploadIcon from "@mui/icons-material/CloudUpload";
import DeleteOutlineRoundedIcon from "@mui/icons-material/DeleteOutlineRounded";
import PhotoLibraryOutlinedIcon from "@mui/icons-material/PhotoLibraryOutlined";
import {
	Alert,
	Box,
	Button,
	CircularProgress,
	Dialog,
	DialogActions,
	DialogContent,
	DialogTitle,
	IconButton,
	ImageList,
	ImageListItem,
	Stack,
	Typography,
	useMediaQuery,
	useTheme,
} from "@mui/material";
import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { useTauriDragDrop } from "@/components/AddModal/useTauriDragDrop";
import { AlertConfirmBox } from "@/components/AlertBox";
import { SmartImage } from "@/components/SmartImage";
import { useGameAlbumFacade } from "@/hooks/features/games/useGameAlbumFacade";
import { useStore } from "@/store/appStore";
import type { AlbumImageRecord } from "@/types";
import { getUserErrorMessage } from "@/utils/errors";
import { getAlbumOriginalUrl, getAlbumThumbnailUrl } from "@/utils/game/album";

/**
 * 游戏相册独立于游戏统计和资料编辑；原图只在打开大图时加载，网格始终使用受管缩略图。
 */
export function Album({ gameId }: { gameId: number }) {
	const { t } = useTranslation();
	const theme = useTheme();
	const addModalOpen = useStore((state) => state.addModalOpen);
	const isExtraLarge = useMediaQuery(theme.breakpoints.up("xl"));
	const isLarge = useMediaQuery(theme.breakpoints.up("lg"));
	const isSmall = useMediaQuery(theme.breakpoints.up("sm"));
	const columns = isExtraLarge ? 5 : isLarge ? 4 : isSmall ? 3 : 2;
	const {
		images,
		isLoading,
		isError,
		error,
		refetch,
		addImages,
		addDroppedImages,
		deleteImage,
		isAdding,
		isDeleting,
		deletingId,
	} = useGameAlbumFacade(gameId);
	const [selectedId, setSelectedId] = useState<string | null>(null);
	const [pendingDelete, setPendingDelete] = useState<AlbumImageRecord | null>(
		null,
	);
	const selectedIndex = useMemo(
		() => images.findIndex((image) => image.id === selectedId),
		[images, selectedId],
	);
	const selectedImage = selectedIndex >= 0 ? images[selectedIndex] : null;
	const { isDragging } = useTauriDragDrop({
		onPathsDropped: (paths) => void addDroppedImages(paths),
		// 相册打开时优先接管原生文件拖拽；卸载后原添加游戏入口自动恢复。
		priority: 100,
		enabled:
			!selectedImage &&
			!pendingDelete &&
			!isLoading &&
			!isError &&
			!isAdding &&
			!isDeleting &&
			!addModalOpen,
	});

	const selectImage = (index: number) => {
		if (index >= 0 && index < images.length) {
			setSelectedId(images[index].id);
		}
	};

	useEffect(() => {
		if (!selectedId) return;
		const handleKeyDown = (event: KeyboardEvent) => {
			if (event.key === "ArrowLeft" && selectedIndex > 0) {
				event.preventDefault();
				const previous = images[selectedIndex - 1];
				if (previous) setSelectedId(previous.id);
			} else if (
				event.key === "ArrowRight" &&
				selectedIndex >= 0 &&
				selectedIndex < images.length - 1
			) {
				event.preventDefault();
				const next = images[selectedIndex + 1];
				if (next) setSelectedId(next.id);
			}
		};
		window.addEventListener("keydown", handleKeyDown);
		return () => window.removeEventListener("keydown", handleKeyDown);
	}, [images, selectedId, selectedIndex]);

	const confirmDelete = async () => {
		if (!pendingDelete) return;
		const targetIndex = images.findIndex(
			(image) => image.id === pendingDelete.id,
		);
		const result = await deleteImage(pendingDelete.id);
		if (
			result?.status !== "file_inaccessible" &&
			selectedId === pendingDelete.id
		) {
			const fallback =
				images[targetIndex + 1] ?? images[targetIndex - 1] ?? null;
			setSelectedId(fallback?.id ?? null);
		}
		setPendingDelete(null);
	};

	return (
		<>
			{isDragging && (
				<Box className="fixed inset-0 z-[9999] bg-[rgba(25,118,210,0.15)] backdrop-blur-sm flex flex-col items-center justify-center pointer-events-none">
					<CloudUploadIcon className="text-[80px] text-[#1976d2] mb-2 opacity-90" />
					<Typography
						variant="h5"
						className="text-2xl font-semibold text-[#1976d2] text-center opacity-90"
					>
						{t("pages.Detail.Album.dragDropHere", "拖拽图片到这里")}
					</Typography>
				</Box>
			)}
			<Box>
				<Stack
					direction="row"
					justifyContent="space-between"
					alignItems="flex-start"
					spacing={2}
					className="mb-4"
				>
					<Box>
						<Typography variant="h6" fontWeight={750}>
							{t("pages.Detail.Album.title", "游戏相册")}
						</Typography>
						<Typography variant="body2" color="text.secondary" className="mt-1">
							{t(
								"pages.Detail.Album.summary",
								"{{count}} 张截图 · 保存为本机文件",
								{ count: images.length },
							)}
						</Typography>
					</Box>
					<Button
						variant="contained"
						startIcon={
							isAdding ? (
								<CircularProgress size={18} color="inherit" />
							) : (
								<AddPhotoAlternateRoundedIcon />
							)
						}
						onClick={() => void addImages()}
						disabled={isAdding || isDeleting}
					>
						{isAdding
							? t("pages.Detail.Album.importing", "正在添加…")
							: t("pages.Detail.Album.addImages", "添加图片")}
					</Button>
				</Stack>

				{isLoading ? (
					<Box className="flex min-h-52 items-center justify-center gap-3">
						<CircularProgress size={24} />
						<Typography color="text.secondary">
							{t("pages.Detail.Album.loading", "正在读取相册…")}
						</Typography>
					</Box>
				) : isError ? (
					<Alert
						severity="error"
						action={
							<Button
								color="inherit"
								size="small"
								onClick={() => void refetch()}
							>
								{t("common.retry", "重试")}
							</Button>
						}
					>
						{getUserErrorMessage(error, t)}
					</Alert>
				) : images.length === 0 ? (
					<Box className="flex min-h-52 flex-col items-center justify-center rounded-[18px] border-2 border-dashed border-solid border-[var(--mui-palette-divider)] bg-[var(--mui-palette-background-paper)] px-5 py-10 text-center">
						<Box className="mb-4 grid h-16 w-16 place-items-center rounded-2xl bg-[rgba(25,118,210,0.1)] text-[#1976d2]">
							<PhotoLibraryOutlinedIcon fontSize="large" />
						</Box>
						<Typography variant="h6" fontWeight={700}>
							{t("pages.Detail.Album.emptyTitle", "相册里还没有图片")}
						</Typography>
						<Typography color="text.secondary" className="mt-1 mb-4">
							{t(
								"pages.Detail.Album.emptyDescription",
								"添加游戏截图，把值得纪念的画面留在这里。",
							)}
						</Typography>
						<Button
							variant="contained"
							startIcon={<AddPhotoAlternateRoundedIcon />}
							onClick={() => void addImages()}
							disabled={isAdding}
						>
							{t("pages.Detail.Album.addImages", "添加图片")}
						</Button>
					</Box>
				) : (
					<ImageList
						cols={columns}
						gap={16}
						className="!m-0"
						aria-label={t("pages.Detail.Album.gridLabel", "游戏相册缩略图")}
					>
						{images.map((image, index) => (
							<ImageListItem
								key={image.id}
								className="group relative overflow-hidden rounded-[10px] bg-[var(--mui-palette-action-hover)] shadow-sm"
							>
								<Box
									component="button"
									type="button"
									className="block aspect-video w-full cursor-zoom-in border-0 bg-transparent p-0"
									aria-label={t(
										"pages.Detail.Album.openImage",
										"查看第 {{index}} 张图片",
										{ index: index + 1 },
									)}
									onClick={() => setSelectedId(image.id)}
								>
									<SmartImage
										src={getAlbumThumbnailUrl(image)}
										alt={image.original_name}
										loading="lazy"
										decoding="async"
										draggable={false}
										className="h-full w-full object-cover transition-transform duration-200 group-hover:scale-[1.02]"
									/>
								</Box>
								<IconButton
									size="small"
									color="error"
									aria-label={t(
										"pages.Detail.Album.deleteNamed",
										"删除 {{name}}",
										{ name: image.original_name },
									)}
									className="!absolute top-2 right-2 z-10 !bg-black/60 !text-white opacity-100 backdrop-blur-sm md:opacity-0 md:group-focus-within:opacity-100 md:group-hover:opacity-100"
									onClick={() => setPendingDelete(image)}
									disabled={isDeleting}
								>
									{isDeleting && deletingId === image.id ? (
										<CircularProgress size={18} color="inherit" />
									) : (
										<DeleteOutlineRoundedIcon fontSize="small" />
									)}
								</IconButton>
							</ImageListItem>
						))}
					</ImageList>
				)}

				<Dialog
					open={Boolean(selectedImage)}
					onClose={() => setSelectedId(null)}
					fullWidth
					maxWidth="xl"
					aria-labelledby="album-viewer-title"
					slotProps={{ paper: { className: "overflow-hidden" } }}
				>
					<DialogTitle
						id="album-viewer-title"
						className="flex items-center justify-between gap-4"
					>
						<Box className="min-w-0">
							<span className="font-bold">
								{t("pages.Detail.Album.viewerTitle", "查看图片")}
							</span>
							{selectedImage && (
								<Typography
									component="span"
									variant="body2"
									color="text.secondary"
									className="ml-3"
								>
									{selectedIndex + 1} / {images.length}
								</Typography>
							)}
						</Box>
						<Stack direction="row" spacing={1}>
							{selectedImage && (
								<Button
									variant="outlined"
									color="error"
									size="small"
									startIcon={<DeleteOutlineRoundedIcon />}
									onClick={() => setPendingDelete(selectedImage)}
									disabled={isDeleting}
								>
									{t("pages.Detail.Album.delete", "删除")}
								</Button>
							)}
							<IconButton
								aria-label={t("pages.Detail.Album.closeViewer", "关闭大图")}
								onClick={() => setSelectedId(null)}
							>
								<CloseRoundedIcon />
							</IconButton>
						</Stack>
					</DialogTitle>
					<DialogContent
						dividers
						className="!p-0 !bg-[var(--mui-palette-action-hover)]"
					>
						{selectedImage && (
							<Box className="relative flex min-h-[58vh] items-center justify-center p-6">
								<IconButton
									aria-label={t("pages.Detail.Album.previous", "上一张")}
									onClick={() => selectImage(selectedIndex - 1)}
									disabled={selectedIndex <= 0}
									className="!absolute left-4 z-10 !bg-[var(--mui-palette-background-paper)] shadow-lg"
								>
									<ChevronLeftRoundedIcon fontSize="large" />
								</IconButton>
								<Box
									component="img"
									src={getAlbumOriginalUrl(selectedImage)}
									alt={selectedImage.original_name}
									draggable={false}
									className="block max-h-[68vh] max-w-full rounded-xl object-contain shadow-xl"
								/>
								<IconButton
									aria-label={t("pages.Detail.Album.next", "下一张")}
									onClick={() => selectImage(selectedIndex + 1)}
									disabled={selectedIndex >= images.length - 1}
									className="!absolute right-4 z-10 !bg-[var(--mui-palette-background-paper)] shadow-lg"
								>
									<ChevronRightRoundedIcon fontSize="large" />
								</IconButton>
							</Box>
						)}
					</DialogContent>
					{selectedImage && (
						<DialogActions className="justify-between gap-3">
							<Typography
								variant="body2"
								color="text.secondary"
								className="min-w-0 flex-1 truncate"
								title={selectedImage.original_name}
							>
								{selectedImage.original_name}
							</Typography>
							<Typography variant="caption" color="text.secondary">
								{selectedImage.width} × {selectedImage.height}
							</Typography>
						</DialogActions>
					)}
				</Dialog>

				<AlertConfirmBox
					open={Boolean(pendingDelete)}
					setOpen={(open) => {
						if (!open && !isDeleting) setPendingDelete(null);
					}}
					title={t("pages.Detail.Album.deleteTitle", "删除这张图片？")}
					message={
						pendingDelete
							? t(
									"pages.Detail.Album.deleteMessage",
									"“{{name}}”会从游戏相册中移除，同时删除保存在本机的图片文件。此操作无法撤销。",
									{ name: pendingDelete.original_name },
								)
							: undefined
					}
					confirmText={t("pages.Detail.Album.confirmDelete", "删除图片")}
					onConfirm={() => void confirmDelete()}
					isLoading={isDeleting}
				/>
			</Box>
		</>
	);
}
