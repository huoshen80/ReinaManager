import { t } from "i18next";
import {
	fetchAllSettings,
	fetchBgmCurrentUserProfile,
} from "@/hooks/queries/useSettings";
import type { HikarinagiStatus } from "@/metadata/api/hikarinagi";
import type { fetchVndbUserCollection } from "@/metadata/api/vndb";
import {
	getAnySourceId,
	type SourceIdentityPayload,
} from "@/metadata/sourceRecord";
import { queryClient, settingsKeys } from "@/providers/queryClient";
import { snackbar } from "@/providers/snackBar";
import type { BgmAuth } from "@/types";
import { PlayStatus } from "@/types/collection";
import type { NextmoePlayState } from "@/types/nextmoe";
import { AppError, getUserErrorMessage } from "@/utils/errors";

export interface CloudPlayStatusContext {
	bgm?: Map<string, PlayStatus>;
	vndb?: Map<string, PlayStatus>;
	hikarinagi?: Map<string, PlayStatus>;
	kun?: Map<string, PlayStatus>;
}

const VNDB_STATUS_LABEL_IDS = {
	PLAYING: 1,
	PLAYED: 2,
	ON_HOLD: 3,
	DROPPED: 4,
	WISH: 5,
} as const;

const VNDB_STATUS_LABEL_NAMES = {
	PLAYING: "Playing",
	PLAYED: "Finished",
	ON_HOLD: "Stalled",
	DROPPED: "Dropped",
	WISH: "Wishlist",
} as const;

export const VNDB_NORMAL_STATUS_LABEL_IDS = [
	VNDB_STATUS_LABEL_IDS.PLAYING,
	VNDB_STATUS_LABEL_IDS.PLAYED,
	VNDB_STATUS_LABEL_IDS.ON_HOLD,
	VNDB_STATUS_LABEL_IDS.DROPPED,
	VNDB_STATUS_LABEL_IDS.WISH,
];

export async function getVndbToken() {
	try {
		const settings = await fetchAllSettings(queryClient);
		return settings.vndb_token ?? "";
	} catch (error) {
		console.error("获取 VNDB Token 失败:", error);
		return "";
	}
}

export function reportBgmCollectionReadError(error: unknown) {
	if (
		error instanceof AppError &&
		error.code === "bgm_collection_read_scope_required"
	) {
		snackbar.warning(getUserErrorMessage(error, t), { preventDuplicate: true });
		return;
	}
	console.error("读取 Bangumi 收藏失败:", error);
}

export async function getBgmUsername(token: string) {
	const auth = queryClient.getQueryData<BgmAuth | null>(
		settingsKeys.oauthSession("bgm"),
	);
	if (auth?.access_token === token && auth.username) return auth.username;
	const profile = await fetchBgmCurrentUserProfile(queryClient, token);
	return profile.username;
}

export function mapBgmTypeToPlayStatus(type?: number | null) {
	switch (type) {
		case PlayStatus.WISH:
		case PlayStatus.PLAYED:
		case PlayStatus.PLAYING:
		case PlayStatus.ON_HOLD:
		case PlayStatus.DROPPED:
			return type;
		default:
			return undefined;
	}
}

export function mapVndbCollectionToPlayStatus(
	collection: Awaited<ReturnType<typeof fetchVndbUserCollection>>,
) {
	if (!collection?.labels?.length) return undefined;

	const hasLabel = (id: number, name: string) =>
		collection.labels.some((label) => label.id === id || label.label === name);

	if (
		hasLabel(VNDB_STATUS_LABEL_IDS.PLAYING, VNDB_STATUS_LABEL_NAMES.PLAYING)
	) {
		return PlayStatus.PLAYING;
	}
	if (hasLabel(VNDB_STATUS_LABEL_IDS.PLAYED, VNDB_STATUS_LABEL_NAMES.PLAYED)) {
		return PlayStatus.PLAYED;
	}
	if (
		hasLabel(VNDB_STATUS_LABEL_IDS.ON_HOLD, VNDB_STATUS_LABEL_NAMES.ON_HOLD)
	) {
		return PlayStatus.ON_HOLD;
	}
	if (
		hasLabel(VNDB_STATUS_LABEL_IDS.DROPPED, VNDB_STATUS_LABEL_NAMES.DROPPED)
	) {
		return PlayStatus.DROPPED;
	}
	if (hasLabel(VNDB_STATUS_LABEL_IDS.WISH, VNDB_STATUS_LABEL_NAMES.WISH)) {
		return PlayStatus.WISH;
	}

	return undefined;
}

export function mapPlayStatusToVndbLabelId(status: PlayStatus) {
	switch (status) {
		case PlayStatus.PLAYING:
			return VNDB_STATUS_LABEL_IDS.PLAYING;
		case PlayStatus.PLAYED:
			return VNDB_STATUS_LABEL_IDS.PLAYED;
		case PlayStatus.ON_HOLD:
			return VNDB_STATUS_LABEL_IDS.ON_HOLD;
		case PlayStatus.DROPPED:
			return VNDB_STATUS_LABEL_IDS.DROPPED;
		case PlayStatus.WISH:
			return VNDB_STATUS_LABEL_IDS.WISH;
		default:
			return undefined;
	}
}

export function mapHikarinagiStatusToPlayStatus(
	status?: HikarinagiStatus | null,
) {
	switch (status) {
		case "GOING":
			return PlayStatus.PLAYING;
		case "COMPLETED":
			return PlayStatus.PLAYED;
		case "ON_HOLD":
			return PlayStatus.ON_HOLD;
		case "DROPPED":
			return PlayStatus.DROPPED;
		case "PLAN":
			return PlayStatus.WISH;
		default:
			return undefined;
	}
}

export function mapPlayStatusToHikarinagiStatus(
	status: PlayStatus,
): HikarinagiStatus {
	switch (status) {
		case PlayStatus.PLAYING:
			return "GOING";
		case PlayStatus.PLAYED:
			return "COMPLETED";
		case PlayStatus.ON_HOLD:
			return "ON_HOLD";
		case PlayStatus.DROPPED:
			return "DROPPED";
		case PlayStatus.WISH:
			return "PLAN";
	}
}

export function mapNextmoeStateToPlayStatus(state?: NextmoePlayState | null) {
	switch (state) {
		case "wish":
			return PlayStatus.WISH;
		case "doing":
			return PlayStatus.PLAYING;
		case "done":
			return PlayStatus.PLAYED;
		case "on_hold":
			return PlayStatus.ON_HOLD;
		case "dropped":
			return PlayStatus.DROPPED;
		default:
			return undefined;
	}
}

export function mapPlayStatusToNextmoeState(
	status: PlayStatus,
): NextmoePlayState {
	switch (status) {
		case PlayStatus.WISH:
			return "wish";
		case PlayStatus.PLAYING:
			return "doing";
		case PlayStatus.PLAYED:
			return "done";
		case PlayStatus.ON_HOLD:
			return "on_hold";
		case PlayStatus.DROPPED:
			return "dropped";
	}
}

export function resolveCloudPlayStatusFromContext(
	game: SourceIdentityPayload,
	context: CloudPlayStatusContext,
) {
	const bgmId = getAnySourceId(game, "bgm");
	const vndbId = getAnySourceId(game, "vndb");
	const hikarinagiId = getAnySourceId(game, "hikarinagi");
	const kunId = getAnySourceId(game, "kun");

	if (bgmId && context.bgm?.has(bgmId)) {
		return context.bgm.get(bgmId);
	}
	if (vndbId && context.vndb?.has(vndbId)) {
		return context.vndb.get(vndbId);
	}
	if (hikarinagiId && context.hikarinagi?.has(hikarinagiId)) {
		return context.hikarinagi.get(hikarinagiId);
	}
	if (kunId && context.kun?.has(kunId)) {
		return context.kun.get(kunId);
	}
	return undefined;
}
