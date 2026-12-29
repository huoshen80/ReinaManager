import { invoke } from "@tauri-apps/api/core";
import type {
	NetworkRequestContext,
	SourceIdMap,
} from "@/metadata/sourceAdapter";
import type { GameMetadataDraft, SourceType } from "@/types";
import type { ApiRateLimitInfo, ApiRateLimitSource } from "@/utils/errors";
import {
	ApiRateLimitError,
	AppError,
	HttpResponseError,
	normalizeTauriError,
} from "@/utils/errors";
import { BaseService } from "./base";

const rateLimitSources: Record<SourceType, ApiRateLimitSource> = {
	bgm: "bgm",
	vndb: "vndb",
	hikarinagi: "hikarinagi",
	ymgal: "ymgal",
	kun: "nextmoe",
	dlsite: "dlsite",
	erogamescape: "erogamescape",
};

export interface MetadataLookupContext extends NetworkRequestContext {
	referencesOnly?: boolean;
	nextmoeUserId?: string;
}

export interface SteamMatches {
	ids: string[];
	incomplete: boolean;
}

type Operation =
	| { action: "get"; external_id: string }
	| { action: "lookup_ids"; source: "bgm" | "vndb"; ids: string[] }
	| { action: "steam_ids"; ids: number[] }
	| { action: "steam_candidates"; ids: string[] }
	| { action: "batch"; ids: readonly string[] }
	| {
			action: "account";
			request: { source: AccountSource; operation: string };
	  };

type AccountSource = Extract<SourceType, "bgm" | "hikarinagi" | "kun" | "vndb">;

type ResolveRequest =
	| {
			action: "get";
			source: SourceType;
			id: string;
			sources: readonly SourceType[];
			expand: boolean;
	  }
	| {
			action: "search";
			steam_app_id?: number;
			query: string;
			limit: number;
			sources: readonly SourceType[];
	  }
	| { action: "ids"; ids: SourceIdMap }
	| {
			action: "select";
			drafts: GameMetadataDraft[];
			sources: readonly SourceType[];
			mixed: boolean;
			expand: boolean;
			finalize: boolean;
	  }
	| {
			action: "expand";
			drafts: GameMetadataDraft[];
			sources: readonly SourceType[];
			expand: boolean;
	  };

interface LookupFailure {
	source?: SourceType;
	message: string;
	status?: number;
	host?: string;
	rate_limit?: {
		reason: ApiRateLimitInfo["reason"];
		status: ApiRateLimitInfo["status"];
		retry_at?: number;
		retry_at_source?: ApiRateLimitInfo["retryAtSource"];
	};
}

function convertFailure(
	error: unknown,
	source: SourceType | undefined,
	operation: Operation | ResolveRequest,
) {
	if (!(error instanceof AppError)) return error;
	const failure = error.cause as LookupFailure | undefined;
	const limit = failure?.rate_limit;
	if (
		error.code === "metadata_lookup_cancelled" ||
		error.code === "oauth_session_changed" ||
		failure?.message?.startsWith("oauth_session_changed:")
	)
		return new DOMException(error.message, "AbortError");
	const limitedSource = failure?.source ?? source;
	if (limit && limitedSource) {
		return new ApiRateLimitError({
			source: rateLimitSources[limitedSource],
			reason: limit.reason,
			status: limit.status,
			retryAt: limit.retry_at ?? undefined,
			retryAtSource: limit.retry_at_source ?? undefined,
			backoffUntil: limit.retry_at ?? undefined,
			fatal: true,
		});
	}
	if (error.code === "http_response_error" && failure?.status && failure.host) {
		// 原生端只返回主机名，认证检查不需要包含查询参数的完整 URL。
		return new HttpResponseError({
			method: operation.action === "get" ? "GET" : "SEARCH",
			url: `https://${failure.host}`,
			status: failure.status,
			statusText: failure.message,
		});
	}
	return error;
}

let nextLookupId = 0;
const requestNamespace = String(performance.timeOrigin);

class MetadataService extends BaseService {
	private async lookup<T>(
		source: SourceType,
		operation: Operation,
		context: MetadataLookupContext,
		token?: string,
	): Promise<T> {
		return this.request<T>(
			{
				source,
				operation,
				options: {
					token,
					referencesOnly: context.referencesOnly,
					userId: context.nextmoeUserId,
				},
			},
			context.signal,
		);
	}

	resolve<T extends ResolveRequest>(request: T, signal?: AbortSignal) {
		type Payload = T extends { action: "search" }
			? { drafts: (GameMetadataDraft & { id_type: SourceType })[] }
			: { data: GameMetadataDraft };
		return this.request<Payload & { failed_sources: SourceType[] }>(
			{ request },
			signal,
		);
	}

	private async request<T>(
		args:
			| {
					source: SourceType;
					operation: Operation;
					options: MetadataLookupContext & { token?: string; userId?: string };
			  }
			| { request: ResolveRequest },
		signal?: AbortSignal,
	): Promise<T> {
		signal?.throwIfAborted();
		const command = "request" in args ? "metadata_resolve" : "metadata_lookup";
		const lookupId = `${requestNamespace}-${++nextLookupId}`;
		const cancel = () => {
			void this.invoke<void>("metadata_cancel_lookup", { lookupId }).catch(
				() => {},
			);
		};
		signal?.addEventListener("abort", cancel, { once: true });
		try {
			const result = await invoke<T>(command, { ...args, lookupId });
			signal?.throwIfAborted();
			return result;
		} catch (error) {
			signal?.throwIfAborted();
			throw convertFailure(
				normalizeTauriError(error, { command }),
				"source" in args ? args.source : undefined,
				"operation" in args ? args.operation : args.request,
			);
		} finally {
			signal?.removeEventListener("abort", cancel);
		}
	}

	get(
		source: SourceType,
		externalId: string,
		context: MetadataLookupContext = {},
		token?: string,
	): Promise<GameMetadataDraft> {
		return this.lookup(
			source,
			{ action: "get", external_id: externalId },
			context,
			token,
		);
	}

	lookupIds(
		target: "kun" | "hikarinagi",
		source: "bgm" | "vndb",
		ids: string[],
		context: MetadataLookupContext,
		token?: string,
	) {
		return this.lookup<Record<string, string[]>>(
			target,
			{ action: "lookup_ids", source, ids },
			context,
			token,
		);
	}

	steamIds(
		source: SourceType,
		ids: number[],
		context: MetadataLookupContext,
		token?: string,
	) {
		return this.lookup<Record<string, SteamMatches>>(
			source,
			{ action: "steam_ids", ids },
			context,
			token,
		);
	}

	steamCandidates(
		source: SourceType,
		ids: string[],
		context: MetadataLookupContext,
		token?: string,
	) {
		return this.lookup<(GameMetadataDraft & { id_type: SourceType })[]>(
			source,
			{ action: "steam_candidates", ids },
			context,
			token,
		);
	}

	batch(
		source: SourceType,
		ids: readonly string[],
		context: MetadataLookupContext,
		token?: string,
	) {
		return this.lookup<GameMetadataDraft[]>(
			source,
			{ action: "batch", ids },
			context,
			token,
		);
	}

	account<T>(
		source: AccountSource,
		operation: string,
		fields: Record<string, unknown>,
		context: MetadataLookupContext,
		token: string,
	): Promise<T> {
		return this.lookup(
			source,
			{
				action: "account",
				request: { ...fields, source, operation },
			},
			context,
			token,
		);
	}
}

export const metadataService = new MetadataService();
