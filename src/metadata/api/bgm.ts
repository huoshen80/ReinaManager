import type { NetworkRequestContext } from "@/metadata/sourceAdapter";
import { metadataService } from "@/services/invoke/metadataService";

export interface BgmUserCollection {
	subject_id: number;
	type: number;
	rate?: number;
	comment?: string | null;
	subject?: {
		id: number;
		name: string;
		name_cn: string;
		date?: string;
		images?: { large?: string; common?: string };
	};
}

export interface BgmUserCollectionModifyPayload {
	type?: number;
	rate?: number;
	comment?: string;
	private?: boolean;
	tags?: string[];
}

export interface BgmUserCollectionsPage {
	total: number;
	limit: number;
	offset: number;
	data: BgmUserCollection[];
}

export interface BgmUserProfile {
	id: number;
	username: string;
	nickname: string;
	sign?: string;
	avatar: { large: string; medium: string; small: string };
}

export interface BgmTokenStatus {
	access_token: string;
	client_id: string;
	expires: number | null;
	scope: string | null;
}

export function fetchBgmById(
	id: string,
	token?: string,
	context: NetworkRequestContext = {},
) {
	return metadataService.get("bgm", id, context, token);
}

export function fetchBgmByName(
	name: string,
	token?: string,
	limit = 25,
	context: NetworkRequestContext = {},
) {
	return metadataService.search("bgm", name, context, limit, token);
}

/**
 * 批量获取 BGM 游戏信息（支持任意数量 ID）
 *
 * 通过多次 API 调用获取多个游戏的信息，请求节奏由统一限速队列控制。
 *
 * @param ids BGM 游戏 ID 数组（如 ["123", "456", "789", ...]，支持任意数量）
 * @param token Bangumi API 访问令牌
 * @returns 包含游戏详细信息的对象数组
 *
 * @example
 * // 获取 50 个游戏（自动控制请求频率）
 * const results = await fetchBgmByIds(idArray, token);
 * // 返回: [{ id_type, sources }, ...]
 */
export function fetchBgmByIds(
	ids: string[],
	token?: string,
	context: NetworkRequestContext = {},
) {
	return metadataService.batch("bgm", ids, context, token);
}

export function fetchCurrentUserProfile(
	token: string,
	context: NetworkRequestContext = {},
) {
	return metadataService.account<BgmUserProfile>(
		"bgm",
		"profile",
		{},
		context,
		token,
	);
}

export function fetchBgmTokenStatus(
	token: string,
	context: NetworkRequestContext = {},
) {
	return metadataService.account<BgmTokenStatus>(
		"bgm",
		"token_status",
		{},
		context,
		token,
	);
}

export function getBgmAvatarUrl(username?: string | null) {
	return username
		? `https://api.bgm.tv/v0/users/${encodeURIComponent(username)}/avatar?type=large`
		: undefined;
}

export function fetchUserCollection(
	username: string,
	subjectId: string,
	token: string,
	context: NetworkRequestContext = {},
) {
	return metadataService.account<{
		type: number;
		rate?: number;
		comment?: string;
	} | null>("bgm", "collection", { username, id: subjectId }, context, token);
}

export function fetchUserGameCollections(
	username: string,
	token: string,
	context: NetworkRequestContext = {},
) {
	return metadataService.account<BgmUserCollection[]>(
		"bgm",
		"collections",
		{ username },
		context,
		token,
	);
}

export function fetchUserGameCollectionsPage(
	username: string,
	token: string,
	params: { limit: number; offset: number },
	context: NetworkRequestContext = {},
) {
	return metadataService.account<BgmUserCollectionsPage>(
		"bgm",
		"collections_page",
		{ username, ...params },
		context,
		token,
	);
}

export function updateUserCollection(
	subjectId: string,
	payload: BgmUserCollectionModifyPayload,
	token: string,
	context: NetworkRequestContext = {},
) {
	return metadataService.account<boolean>(
		"bgm",
		"update_collection",
		{ id: subjectId, payload },
		context,
		token,
	);
}
