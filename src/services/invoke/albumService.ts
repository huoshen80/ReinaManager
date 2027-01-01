import type {
	AlbumDeleteResult,
	AlbumImageRecord,
	AlbumImportResult,
} from "@/types";
import { BaseService } from "./base";

class AlbumService extends BaseService {
	async list(gameId: number): Promise<AlbumImageRecord[]> {
		return this.invoke<AlbumImageRecord[]>("list_album_images", { gameId });
	}

	async importImages(
		gameId: number,
		sourcePaths: string[],
	): Promise<AlbumImportResult> {
		return this.invoke<AlbumImportResult>("import_album_images", {
			gameId,
			sourcePaths,
		});
	}

	async deleteImage(imageId: string): Promise<AlbumDeleteResult> {
		return this.invoke<AlbumDeleteResult>("delete_album_image", { imageId });
	}
}

export const albumService = new AlbumService();
