import { getDisplayGameData } from "@/metadata/data/dataTransform";
import {
	GameMetadataSession,
	mixedCandidatesFromDrafts,
} from "@/metadata/data/gameMetadataService";
import {
	getGameIdentityKeys,
	type MixedSourceEnabled,
	type MixedSourceSelection,
} from "@/metadata/data/metadata";
import { candidateSourcesToGameSources } from "@/metadata/sourceCandidate";
import { getSourceRecordMap } from "@/metadata/sourceRecord";
import { getRuntimeSourceAdapter } from "@/metadata/sourceRegistry";
import i18n from "@/providers/i18n";
import { gameService, type UserSettings } from "@/services/invoke";
import { getMetadataRequestContext } from "@/services/requestContext";
import type {
	FullGameData,
	GameMetadataDraft,
	GameSourceRecord,
	SourceCandidateRecord,
	SourceType,
	UpdateGameParams,
} from "@/types";
import { isSourceType } from "@/types";
import { isAbortError } from "@/utils/async";
import { getUserErrorMessage } from "@/utils/errors";
import { getGameDisplayName } from "@/utils/game";

const providers = ["hikarinagi", "kun"] as const;
const identities = ["bgm", "vndb"] as const;
type LookupMatches = Partial<Record<(typeof providers)[number], string[]>>;
type CandidateDraft = GameMetadataDraft & { id_type: SourceType };

export interface LibraryEnrichmentItem {
	game: FullGameData;
	name: string;
	draft: GameMetadataDraft;
	failedSources: SourceType[];
	ambiguousSources: SourceType[];
	skippedConflicts: string[];
	conflicts: string[];
	associationConflicts: string[];
	error?: string;
	completed?: boolean;
}

export function enrichmentSources(
	sources: readonly SourceType[],
	settings: UserSettings,
) {
	return sources.filter(
		(source) =>
			(source !== "bgm" || settings.bgm_auth?.access_token) &&
			(source !== "hikarinagi" || settings.hikarinagi_auth?.access_token),
	);
}

function lookupId(game: FullGameData, source: (typeof identities)[number]) {
	const id = game.sources
		.find((record) => record.source === source)
		?.external_id?.toLowerCase();
	if (!id || !getRuntimeSourceAdapter(source).validateId(id)) return;
	const number = source === "vndb" ? id.slice(1) : id;
	if (
		!number.startsWith("0") &&
		number.length <= 20 &&
		BigInt(number) <= 18_446_744_073_709_551_615n
	)
		return id;
}

/** 旧版 Kungal 快照没有可用的关联 ID，只能用反查到的完整资料替换。 */
export function isLegacyKun(
	record: GameSourceRecord | SourceCandidateRecord | undefined,
) {
	return record?.source === "kun" && !record.external_id && record.data != null;
}

function needsMetadata(record?: GameSourceRecord) {
	return record?.data == null || isLegacyKun(record);
}

export function canEnrichGame(
	game: FullGameData,
	enabled: readonly SourceType[],
) {
	const records = getSourceRecordMap(game);
	const available = new Set<SourceType>();
	for (const [source, record] of records) {
		const adapter = getRuntimeSourceAdapter(source);
		if (!record.external_id || !adapter.validateId(record.external_id))
			continue;
		available.add(source);
		for (const target of adapter.associatedSourceKeys ?? [])
			available.add(target);
	}
	if (identities.some((source) => lookupId(game, source))) {
		for (const source of providers) available.add(source);
	}
	return enabled.some(
		(source) => available.has(source) && needsMetadata(records.get(source)),
	);
}

export function createLibraryEnrichmentItems(
	games: FullGameData[],
	enabledSources: readonly SourceType[],
): LibraryEnrichmentItem[] {
	const items = games
		.filter((game) => canEnrichGame(game, enabledSources))
		.map(
			(game): LibraryEnrichmentItem => ({
				game,
				name: getGameDisplayName(getDisplayGameData(game)),
				draft: {
					sources: game.sources.flatMap(({ source, external_id, data }) =>
						isSourceType(source) &&
						enabledSources.includes(source) &&
						data == null &&
						external_id &&
						getRuntimeSourceAdapter(source).validateId(external_id)
							? [{ source, external_id, data }]
							: [],
					),
				},
				failedSources: [],
				ambiguousSources: [],
				skippedConflicts: [],
				conflicts: [],
				associationConflicts: [],
			}),
		);
	return checkLibraryEnrichmentConflicts(items, games);
}

function idConflict(source: SourceType, old: string, next: string) {
	return i18n.t(
		"libraryEnrichment.idConflict",
		"{{source}} 有两个不同的 ID（{{old}}、{{next}}），无法自动选择。",
		{
			source: getRuntimeSourceAdapter(source).label,
			old,
			next,
		},
	);
}

/** 只有缺少 ID 的旧版 Kungal 资料允许替换，其余来源只补缺。 */
export function buildLibraryEnrichmentUpdate(
	item: LibraryEnrichmentItem,
	game: FullGameData,
): UpdateGameParams {
	const additions = item.draft.sources.filter((record) => {
		const existing = game.sources.find((old) => old.source === record.source);
		return (
			!existing ||
			(needsMetadata(existing) &&
				record.data != null &&
				(!existing.external_id || existing.external_id === record.external_id))
		);
	});
	// 已有多份完整资料时保留用户选择的显示源，仅有 ID 的记录不计入。
	const switchToMixed =
		game.sources.filter((record) => record.data != null).length === 1 &&
		additions.some(
			(record) =>
				record.data != null &&
				!game.sources.some(
					(old) => old.source === record.source && old.data != null,
				),
		);
	return {
		upsert_sources: candidateSourcesToGameSources(additions),
		tag_origins: item.draft.tag_origins,
		tag_refs: item.draft.tag_refs,
		...(switchToMixed ? { id_type: "mixed" } : {}),
	};
}

/** 同时索引库内身份与本轮草稿；排除自身，避免第一项自动占用身份。 */
export function checkLibraryEnrichmentConflicts(
	items: LibraryEnrichmentItem[],
	games: FullGameData[],
): LibraryEnrichmentItem[] {
	const library = new Map(games.map((game) => [game.id, game]));
	const names = new Map<number, string>(
		items.map((item) => [item.game.id, item.name]),
	);
	for (const game of games)
		names.set(game.id, getGameDisplayName(getDisplayGameData(game)));
	const owners = new Map<string, Set<number>>();
	// 不同版本可能共用 VNDB 条目。库内已有归属时，新增关联不参与原游戏的判重。
	const proposedVndb = new Map<string, Set<number>>();
	const register = (
		id: number,
		payload: FullGameData | GameMetadataDraft,
		isDraft = false,
	) => {
		for (const identity of getGameIdentityKeys(payload)) {
			const key = identity.toLowerCase();
			const index = isDraft && key.startsWith("vndb:") ? proposedVndb : owners;
			const members = index.get(key) ?? new Set<number>();
			members.add(id);
			index.set(key, members);
		}
	};
	for (const game of games) register(game.id, game);
	for (const item of items) register(item.game.id, item.draft, true);
	return items.map((item) => {
		const game = library.get(item.game.id);
		let draft = item.draft;
		const conflicts = [...item.associationConflicts];
		if (
			!game ||
			game.id_type !== item.game.id_type ||
			item.game.sources.some((before) => {
				const current = game?.sources.find(
					(record) => record.source === before.source,
				);
				return (
					before.external_id !== current?.external_id ||
					(before.data != null && current?.data == null)
				);
			})
		) {
			conflicts.push(
				i18n.t(
					"libraryEnrichment.changed",
					"游戏已删除或来源已更改，请关闭后重新打开。",
				),
			);
		}
		for (const record of [...item.game.sources, ...item.draft.sources]) {
			if (!isSourceType(record.source) || !record.external_id) continue;
			const existing = game?.sources.find(
				(old) => old.source === record.source,
			);
			const source = getRuntimeSourceAdapter(record.source).label;
			if (
				existing?.external_id &&
				existing.external_id !== record.external_id
			) {
				conflicts.push(
					idConflict(record.source, existing.external_id, record.external_id),
				);
			}
			const key = `${record.source}:${record.external_id.toLowerCase()}`;
			const members = owners.get(key) ?? proposedVndb.get(key);
			if (!members) continue;
			const others = [...members].filter((id) => id !== item.game.id);
			if (!others.length) continue;
			if (record.source === "vndb" && !existing?.external_id) {
				draft = {
					...draft,
					sources: draft.sources.filter((r) => r !== record),
				};
				continue;
			}
			conflicts.push(
				i18n.t(
					"libraryEnrichment.libraryConflict",
					"这款游戏和《{{games}}》都指向 {{source}} {{id}}，请核对关联。",
					{
						source,
						id: record.external_id,
						games: others.map((id) => names.get(id)).join("、"),
					},
				),
			);
		}
		return { ...item, draft, conflicts: [...new Set(conflicts)] };
	});
}

/** 每款游戏只用一个身份反查两个平台，Bangumi 未命中或失败时也不回退到 VNDB。 */
async function lookupMissingProviders(
	items: LibraryEnrichmentItem[],
	enabled: readonly SourceType[],
	session: GameMetadataSession,
) {
	const matches = new Map<LibraryEnrichmentItem, LookupMatches>();
	for (const source of identities) {
		const group = items.flatMap((item) => {
			if (matches.has(item)) return [];
			const id = lookupId(item.game, source);
			if (!id) return [];
			const found: LookupMatches = {};
			matches.set(item, found);
			return [{ item, id, found }];
		});
		if (!group.length) continue;
		for (const target of providers) {
			if (!enabled.includes(target)) continue;
			const requests = group.filter(
				({ item }) =>
					![...item.game.sources, ...item.draft.sources].some(
						(record) =>
							record.source === target &&
							!isLegacyKun(record) &&
							(record.data != null || record.external_id),
					),
			);
			if (!requests.length) continue;
			let results: Record<string, string[]>;
			try {
				results = await session.lookupIds(
					target,
					source,
					requests.map((r) => r.id),
				);
			} catch (error) {
				if (isAbortError(error)) throw error;
				for (const { item } of requests) markFailed(item, target);
				continue;
			}
			for (const { id, found } of requests) found[target] = results[id];
		}
	}
	return matches;
}

function markFailed(item: LibraryEnrichmentItem, source: SourceType) {
	if (!item.failedSources.includes(source)) item.failedSources.push(source);
}

function sameId(record: SourceCandidateRecord, id: string) {
	return record.source === "vndb"
		? record.external_id.toLowerCase() === id.toLowerCase()
		: record.external_id === id;
}

function addRecord(
	item: LibraryEnrichmentItem,
	record: SourceCandidateRecord,
	enabled: readonly SourceType[],
) {
	const index = item.draft.sources.findIndex(
		(old) => old.source === record.source,
	);
	const saved = item.game.sources.find((old) => old.source === record.source);
	const id = saved?.external_id || item.draft.sources[index]?.external_id;
	// 未启用的来源也参与已有身份校验，但不能新增记录。
	if (id && !sameId(record, id)) {
		item.associationConflicts.push(
			idConflict(record.source, id, record.external_id),
		);
	} else if (needsMetadata(saved) && enabled.includes(record.source)) {
		if (id && id !== record.external_id)
			record = { ...record, external_id: id };
		if (index < 0) item.draft.sources.push(record);
		else if (record.data != null) item.draft.sources[index] = record;
	}
}

function addProvider(
	item: LibraryEnrichmentItem,
	draft: GameMetadataDraft,
	enabled: readonly SourceType[],
) {
	for (const record of draft.sources) addRecord(item, record, enabled);
	if (draft.tag_origins?.length) {
		item.draft.tag_origins = draft.tag_origins;
		item.draft.tag_refs = draft.sources.filter((record) => record.data == null);
	}
}

async function discoverAssociations(
	item: LibraryEnrichmentItem,
	lookup: LookupMatches,
	enabled: readonly SourceType[],
	session: GameMetadataSession,
	candidates?: CandidateDraft[],
) {
	const saved = getSourceRecordMap(item.game);
	for (const source of providers) {
		if (
			item.draft.sources.some(
				(record) => record.source === source && record.data != null,
			)
		)
			continue;
		const original = saved.get(source);
		const adapter = getRuntimeSourceAdapter(source);
		const id = original?.external_id;
		const ids = id && adapter.validateId(id) ? [id] : (lookup[source] ?? []);
		if (!ids.length) continue;
		const missing = adapter.associatedSourceKeys?.some(
			(target) =>
				enabled.includes(target) &&
				!saved.get(target)?.external_id &&
				saved.get(target)?.data == null &&
				!item.draft.sources.some((record) => record.source === target),
		);
		const fetchData = enabled.includes(source) && needsMetadata(original);
		if (!fetchData && !missing) continue;
		// 有歧义的来源只在单个游戏确认时获取详情，不从未选定的作品继续扩展。
		const needsChoice = ids.length > 1 || item.failedSources.includes(source);
		if (ids.length > 1) item.ambiguousSources.push(source);
		if (needsChoice && !candidates) continue;
		for (const externalId of ids) {
			try {
				const draft = await session.getGameByIdDraft(externalId, source, {
					referencesOnly: source === "kun" && !fetchData,
					keepAllReferences: true,
				});
				// 先核对整份候选，避免冲突来源的其他关联 ID、标签或卡片进入补全结果。
				const mismatch = draft.sources.find((record) => {
					const known = saved.get(record.source)?.external_id;
					return known && !sameId(record, known);
				});
				if (mismatch) {
					item.skippedConflicts.push(
						i18n.t(
							"libraryEnrichment.skippedConflict",
							"已跳过 {{source}} {{id}}。它关联的是 {{target}} {{next}}，库中记录的是 {{target}} {{old}}。",
							{
								source: adapter.label,
								id: externalId,
								target: getRuntimeSourceAdapter(mismatch.source).label,
								next: mismatch.external_id,
								old: saved.get(mismatch.source)?.external_id,
							},
						),
					);
					// 已有 ID 的空资料也不能在第二阶段绕过校验重新获取。
					item.draft.sources = item.draft.sources.filter(
						(r) => r.source !== source,
					);
					continue;
				}
				if (fetchData) candidates?.push({ ...draft, id_type: source });
				if (!needsChoice) addProvider(item, draft, enabled);
			} catch (error) {
				if (isAbortError(error)) throw error;
				markFailed(item, source);
			}
		}
	}
}

export async function prepareLibraryEnrichment(
	items: LibraryEnrichmentItem[],
	selected: ReadonlySet<number>,
	enabled: readonly SourceType[],
	signal: AbortSignal,
	onProgress: (
		stage: "primary" | "expansion",
		completed: number,
		total: number,
	) => void,
	candidates?: CandidateDraft[],
): Promise<LibraryEnrichmentItem[]> {
	const session = new GameMetadataSession({
		...getMetadataRequestContext({ signal }),
		mixedEnabledSources: enabled,
	});
	let next = items.map(
		(item): LibraryEnrichmentItem =>
			selected.has(item.game.id)
				? {
						...item,
						draft: {
							...item.draft,
							sources: item.draft.sources.filter((record) =>
								enabled.includes(record.source),
							),
						},
						completed: false,
						error: undefined,
						associationConflicts: [],
						skippedConflicts: [],
						failedSources: [],
						ambiguousSources: [],
					}
				: item,
	);
	const targets = next.filter((item) => selected.has(item.game.id));
	onProgress("primary", 0, targets.length);
	const matches = await lookupMissingProviders(targets, enabled, session);
	for (const [index, item] of targets.entries()) {
		if (signal.aborted) break;
		try {
			await discoverAssociations(
				item,
				matches.get(item) ?? {},
				enabled,
				session,
				candidates,
			);
		} catch (error) {
			// 用户取消时保留本轮进度，账号切换等其它中断仍须终止整次请求。
			if (signal.aborted && isAbortError(error)) break;
			throw error;
		}
		onProgress("primary", index + 1, targets.length);
	}
	const library = await gameService.getAllGames();
	next = checkLibraryEnrichmentConflicts(next, library);
	if (signal.aborted) return next;
	const expandable = next.filter(
		(item) => selected.has(item.game.id) && !item.conflicts.length,
	);
	onProgress("expansion", 0, expandable.length);
	for (const [index, item] of expandable.entries()) {
		if (signal.aborted) break;
		// 每个关联来源独立补缺，避免一个来源限流时丢弃其他已成功的详情。
		const pending = item.draft.sources.filter(
			(record) =>
				record.data == null && !item.failedSources.includes(record.source),
		);
		const results = await Promise.allSettled(
			pending.map(({ source, external_id }) =>
				session.getGameByIdResult(external_id, source, false),
			),
		);
		if (signal.aborted) break;
		for (const [i, result] of results.entries()) {
			const { source } = pending[i];
			if (result.status === "rejected") {
				if (isAbortError(result.reason)) throw result.reason;
				markFailed(item, source);
				item.error ??= getUserErrorMessage(
					result.reason,
					i18n.t.bind(i18n),
					i18n.t("errors.unknownError", "未知错误"),
				);
				continue;
			}
			for (const record of result.value.data.sources)
				if (record.source === source) addRecord(item, record, enabled);
		}
		if (
			item.skippedConflicts.length &&
			!item.failedSources.length &&
			!candidates?.length &&
			!item.draft.sources.some((record) => record.data != null)
		) {
			item.associationConflicts.push(...item.skippedConflicts);
			item.skippedConflicts = [];
		}
		item.completed = true;
		onProgress("expansion", index + 1, expandable.length);
	}
	return checkLibraryEnrichmentConflicts(next, library);
}

export async function prepareGameEnrichment(
	game: FullGameData,
	signal: AbortSignal,
	enabled: readonly SourceType[],
) {
	const items = createLibraryEnrichmentItems([game], enabled);
	if (!items.length) return;
	const drafts: CandidateDraft[] = [];
	const [item] = await prepareLibraryEnrichment(
		items,
		new Set([game.id]),
		enabled,
		signal,
		() => {},
		drafts,
	);
	signal.throwIfAborted();
	for (const record of item.draft.sources) {
		if (
			record.data != null &&
			!drafts.some((draft) => draft.id_type === record.source)
		)
			drafts.push({ id_type: record.source, sources: [record] });
	}
	return { item, candidates: mixedCandidatesFromDrafts(drafts) };
}

export function selectGameEnrichment(
	item: LibraryEnrichmentItem,
	selection: MixedSourceSelection,
	enabled: MixedSourceEnabled,
	enabledSources: readonly SourceType[],
): LibraryEnrichmentItem {
	const selected: LibraryEnrichmentItem = {
		...item,
		draft: { sources: [] },
		associationConflicts: [...item.associationConflicts],
	};
	for (const candidate of Object.values(selection)) {
		if (!candidate || !enabled[candidate.source]) continue;
		addProvider(selected, candidate.draft, enabledSources);
	}
	// 确认弹窗只写入选中的完整来源，关联 ID 不能补回未勾选的卡片。
	selected.draft.sources = selected.draft.sources.filter(
		(record) => record.data != null,
	);
	return selected;
}

export async function applyLibraryEnrichment(items: LibraryEnrichmentItem[]) {
	const games = await gameService.getAllGames();
	const checked = checkLibraryEnrichmentConflicts(items, games);
	const byId = new Map(games.map((game) => [game.id, game]));
	const updates: Array<[number, UpdateGameParams]> = [];
	for (const item of checked) {
		const game = byId.get(item.game.id);
		if (!game || item.conflicts.length || !item.completed) continue;
		const payload = buildLibraryEnrichmentUpdate(item, game);
		item.game = game;
		if (payload.upsert_sources?.some((record) => record.data != null))
			updates.push([game.id, payload]);
	}
	return {
		items: checked,
		games: updates.length ? await gameService.updateBatch(updates) : [],
	};
}
