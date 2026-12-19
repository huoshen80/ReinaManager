import type {
	GameMetadataDraft,
	GameSourceRecord,
	JsonValue,
	SourceCandidateRecord,
	SourceType,
} from "@/types";

export interface SourceDisplayFields {
	image?: string;
	name?: string;
	name_cn?: string;
	summary?: string;
	tags?: string[];
	rank?: number;
	score?: number;
	developer?: string;
	all_titles?: string[];
	aliases?: string[];
	average_hours?: number;
	nsfw?: boolean;
	date?: string;
}

export function candidateSourcesToGameSources(
	sources: readonly SourceCandidateRecord[],
): GameSourceRecord[] {
	return sources.map((record) => ({
		source: record.source,
		external_id: record.external_id,
		data: record.data as JsonValue,
	}));
}

export function getCandidateSourceRecord(
	candidate: GameMetadataDraft,
	source: SourceType,
): SourceCandidateRecord | undefined {
	const nativeRecord = candidate.sources?.find(
		(record) => record.source === source,
	);
	if (nativeRecord) {
		return nativeRecord;
	}
}

export function getCandidateSourceId(
	candidate: GameMetadataDraft,
	source: SourceType,
): string | undefined {
	return getCandidateSourceRecord(candidate, source)?.external_id;
}

export function getCandidateSourceData<TData = unknown>(
	candidate: GameMetadataDraft,
	source: SourceType,
): TData | undefined {
	return getCandidateSourceRecord(candidate, source)?.data as TData | undefined;
}

export interface SourceCandidate {
	source: SourceType;
	externalId: string;
	display: SourceDisplayFields;
	draft: GameMetadataDraft;
}
