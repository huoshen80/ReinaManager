import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { albumService } from "@/services/invoke";
import type { AlbumImageRecord } from "@/types";

export const albumKeys = {
	all: ["albums"] as const,
	forGame: (gameId: number) => [...albumKeys.all, gameId] as const,
};

function sortImages(images: AlbumImageRecord[]) {
	return [...images].sort(
		(left, right) =>
			left.sort_order - right.sort_order || left.created_at - right.created_at,
	);
}

export function useAlbumResources(gameId: number) {
	const queryClient = useQueryClient();
	const imagesQuery = useQuery({
		queryKey: albumKeys.forGame(gameId),
		queryFn: () => albumService.list(gameId),
		enabled: gameId > 0,
	});
	const importMutation = useMutation({
		mutationFn: (sourcePaths: string[]) =>
			albumService.importImages(gameId, sourcePaths),
		onSuccess: (result) => {
			if (result.images.length === 0) return;
			queryClient.setQueryData<AlbumImageRecord[]>(
				albumKeys.forGame(gameId),
				(current) => sortImages([...(current ?? []), ...result.images]),
			);
		},
	});
	const deleteMutation = useMutation({
		mutationFn: (imageId: string) => albumService.deleteImage(imageId),
		onSuccess: (result, imageId) => {
			// 文件无法访问时后端会保留记录，界面不能先把图片从网格中抹掉。
			if (result.status === "file_inaccessible") return;
			queryClient.setQueryData<AlbumImageRecord[]>(
				albumKeys.forGame(gameId),
				(current) =>
					current ? current.filter((image) => image.id !== imageId) : current,
			);
		},
	});

	return {
		images: imagesQuery.data ?? [],
		isLoading: imagesQuery.isLoading,
		isError: imagesQuery.isError,
		error: imagesQuery.error,
		refetch: imagesQuery.refetch,
		importMutation,
		deleteMutation,
	};
}
