import { metadataService } from "@/services/invoke/metadataService";
import type { GameMetadataDraft } from "@/types";
import type {
	MetadataRequestContext,
	NetworkRequestContext,
} from "../sourceAdapter";

export interface VndbAuthInfo {
	id: string;
	username: string;
	permissions: string[];
}

export interface VndbUserLabel {
	id: number;
	label: string;
	private: boolean;
	count: number;
}

export interface VndbUserCollectionLabel {
	id: number;
	label: string;
}

export interface VndbUserCollectionItem {
	id: string;
	labels: VndbUserCollectionLabel[];
}

export interface VndbUserImportItem extends VndbUserCollectionItem {
	metadata: GameMetadataDraft;
	notes?: string | null;
	vote?: number | null;
}

export interface VndbUserCollectionsPage {
	results: VndbUserCollectionItem[];
	more: boolean;
	count?: number;
}

export interface UpdateVndbUserCollectionPayload {
	vote?: number | null;
	notes?: string | null;
	started?: string | null;
	finished?: string | null;
	labels?: number[];
	labels_set?: number[];
	labels_unset?: number[];
}

export function fetchVndbByName(
	name: string,
	context: MetadataRequestContext,
	limit = 25,
) {
	return metadataService.search("vndb", name, context, limit);
}

export function fetchVndbById(id: string, context: MetadataRequestContext) {
	return metadataService.get("vndb", id, context);
}

export async function fetchVNDBByIds(
	ids: string[],
	context: MetadataRequestContext,
): Promise<GameMetadataDraft[]> {
	const drafts = await metadataService.batch("vndb", ids, context);
	return drafts.map(({ sources }) => ({ sources }));
}

export function fetchVndbCurrentUserProfile(
	token: string,
	context: NetworkRequestContext = {},
) {
	return metadataService.account<VndbAuthInfo | null>(
		"vndb",
		"profile",
		{},
		context,
		token,
	);
}

export function fetchVndbUserLabels(
	token: string,
	userId?: string,
	context: NetworkRequestContext = {},
) {
	return metadataService.account<VndbUserLabel[]>(
		"vndb",
		"labels",
		{ user_id: userId },
		context,
		token,
	);
}

export function fetchVndbUserCollection(
	vndbId: string,
	token: string,
	userId?: string,
	context: NetworkRequestContext = {},
) {
	return metadataService.account<VndbUserCollectionItem | null>(
		"vndb",
		"collection",
		{ id: vndbId, user_id: userId },
		context,
		token,
	);
}

export function fetchVndbUserCollections(
	token: string,
	userId?: string,
	context: NetworkRequestContext = {},
) {
	return metadataService.account<VndbUserCollectionItem[]>(
		"vndb",
		"collections",
		{ user_id: userId },
		context,
		token,
	);
}

export function fetchVndbUserCollectionsPage(
	token: string,
	params: { userId: string; page: number; count?: boolean },
	context: NetworkRequestContext = {},
) {
	return metadataService.account<VndbUserCollectionsPage>(
		"vndb",
		"collections_page",
		{ user_id: params.userId, page: params.page, count: params.count },
		context,
		token,
	);
}

export function fetchVndbUserImportCollections(
	token: string,
	userId: string,
	context: MetadataRequestContext,
) {
	return metadataService.account<VndbUserImportItem[]>(
		"vndb",
		"import_collections",
		{ user_id: userId },
		context,
		token,
	);
}

export function updateVndbUserCollection(
	vndbId: string,
	payload: UpdateVndbUserCollectionPayload,
	token: string,
	context: NetworkRequestContext = {},
) {
	return metadataService.account<boolean>(
		"vndb",
		"update_collection",
		{ id: vndbId, payload },
		context,
		token,
	);
}
