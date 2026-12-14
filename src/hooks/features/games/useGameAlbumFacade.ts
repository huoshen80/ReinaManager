import { extname } from "pathe";
import { useTranslation } from "react-i18next";
import { useAlbumResources } from "@/hooks/queries/useAlbums";
import { snackbar } from "@/providers/snackBar";
import { handleAlbumImageFiles } from "@/services/fs/fileDialog";
import type { AlbumDeleteResult } from "@/types";
import { getUserErrorMessage } from "@/utils/errors";

const ALBUM_IMAGE_EXTENSIONS = new Set([
	".png",
	".jpg",
	".jpeg",
	".webp",
	".bmp",
]);

/**
 * 相册业务门面：页面只关心“添加、查看、删除”，文件选择、写入和结果提示在这里组合。
 */
export function useGameAlbumFacade(gameId: number) {
	const { t } = useTranslation();
	const resources = useAlbumResources(gameId);

	const importPaths = async (paths: string[]) => {
		try {
			const result = await resources.importMutation.mutateAsync(paths);
			if (result.failures.length === 0) {
				snackbar.success(
					t("pages.Detail.Album.importSuccess", "已添加 {{count}} 张图片", {
						count: result.images.length,
					}),
				);
				return;
			}
			const firstFailure = result.failures[0];
			if (result.images.length > 0) {
				snackbar.warning(
					t(
						"pages.Detail.Album.importPartial",
						"已添加 {{success}} 张，{{failed}} 张失败。{{file}}：{{reason}}",
						{
							success: result.images.length,
							failed: result.failures.length,
							file: firstFailure.file_name,
							reason: firstFailure.message,
						},
					),
				);
			} else {
				snackbar.error(
					t(
						"pages.Detail.Album.importAllFailed",
						"图片未能添加。{{file}}：{{reason}}",
						{
							file: firstFailure.file_name,
							reason: firstFailure.message,
						},
					),
				);
			}
		} catch (error) {
			snackbar.error(
				t("pages.Detail.Album.importFailed", "导入相册失败：{{error}}", {
					error: getUserErrorMessage(error, t),
				}),
			);
		}
	};

	const addImages = async () => {
		let paths: string[];
		try {
			paths = await handleAlbumImageFiles();
		} catch (error) {
			snackbar.error(
				t("pages.Detail.Album.selectFailed", "选择图片失败：{{error}}", {
					error: getUserErrorMessage(error, t),
				}),
			);
			return;
		}
		if (paths.length === 0) return;
		await importPaths(paths);
	};

	const addDroppedImages = async (paths: string[]) => {
		const imagePaths = paths.filter((path) =>
			ALBUM_IMAGE_EXTENSIONS.has(extname(path).toLowerCase()),
		);
		if (imagePaths.length === 0) {
			snackbar.error(
				t(
					"pages.Detail.Album.dropNoSupportedImages",
					"请拖入 PNG、JPEG、WebP 或 BMP 图片",
				),
			);
			return;
		}
		const ignored = paths.length - imagePaths.length;
		if (ignored > 0) {
			snackbar.warning(
				t(
					"pages.Detail.Album.dropIgnoredFiles",
					"已忽略 {{count}} 个不支持的文件",
					{
						count: ignored,
					},
				),
			);
		}
		await importPaths(imagePaths);
	};

	const deleteImage = async (
		imageId: string,
	): Promise<AlbumDeleteResult | null> => {
		try {
			const result = await resources.deleteMutation.mutateAsync(imageId);
			switch (result.status) {
				case "deleted":
					snackbar.success(
						t("pages.Detail.Album.deleteSuccess", "图片已从相册移除"),
					);
					break;
				case "missing_file":
					snackbar.warning(
						t(
							"pages.Detail.Album.fileMissing",
							"图片文件已不存在，相册记录已清理",
						),
					);
					break;
				case "deleted_with_warning":
					snackbar.warning(
						result.message ??
							t(
								"pages.Detail.Album.deleteCleanupWarning",
								"图片已从相册移除，但临时回收文件未能清理",
							),
					);
					break;
				case "file_inaccessible":
					snackbar.error(
						t(
							"pages.Detail.Album.fileInaccessible",
							"无法访问图片文件，记录已保留：{{reason}}",
							{ reason: result.message ?? "" },
						),
					);
					break;
			}
			return result;
		} catch (error) {
			snackbar.error(
				t("pages.Detail.Album.deleteFailed", "删除图片失败：{{error}}", {
					error: getUserErrorMessage(error, t),
				}),
			);
			return null;
		}
	};

	return {
		...resources,
		addImages,
		addDroppedImages,
		deleteImage,
		isAdding: resources.importMutation.isPending,
		isDeleting: resources.deleteMutation.isPending,
		deletingId: resources.deleteMutation.variables,
	};
}
