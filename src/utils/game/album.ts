import { convertFileSrc } from "@tauri-apps/api/core";
import { join } from "pathe";
import { getAppDataDirPath } from "@/services/fs/pathCache";
import type { AlbumImageRecord } from "@/types";

export function getAlbumOriginalUrl(image: AlbumImageRecord): string {
	return convertFileSrc(
		join(
			getAppDataDirPath(),
			"albums",
			String(image.game_id),
			"originals",
			`${image.id}.${image.extension}`,
		),
	);
}

export function getAlbumThumbnailUrl(image: AlbumImageRecord): string {
	return convertFileSrc(
		join(
			getAppDataDirPath(),
			"albums",
			String(image.game_id),
			"thumbs",
			`${image.id}.webp`,
		),
	);
}
