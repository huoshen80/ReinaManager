import { invoke } from "@tauri-apps/api/core";
import i18n from "i18next";
import type { NetworkRequestContext } from "@/metadata/sourceAdapter";
import { DEFAULT_METADATA_SEARCH_LIMIT } from "@/metadata/sourceAdapter";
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
	spoilerLevel?: number;
	referencesOnly?: boolean;
	nextmoeUserId?: string;
}

export interface MetadataPreferences {
	mixedSources: SourceType[];
	language: string;
	spoilerLevel: number;
	proxyUrl: string;
}

type Operation =
	| { action: "search"; query: string; limit: number }
	| { action: "get"; external_id: string }
	| { action: "batch"; ids: readonly string[] }
	| {
			action: "account";
			request: { source: AccountSource; operation: string };
	  };

type AccountSource = Extract<SourceType, "bgm" | "hikarinagi" | "kun" | "vndb">;

interface LookupFailure {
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
	source: SourceType,
	operation: Operation,
) {
	if (!(error instanceof AppError)) return error;
	const failure = error.cause as LookupFailure | undefined;
	const limit = failure?.rate_limit;
	if (limit) {
		return new ApiRateLimitError({
			source: rateLimitSources[source],
			reason: limit.reason,
			status: limit.status,
			retryAt: limit.retry_at ?? undefined,
			retryAtSource: limit.retry_at_source ?? undefined,
			backoffUntil: limit.retry_at ?? undefined,
			fatal: true,
		});
	}
	if (failure?.status && failure.host) {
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
		const { signal } = context;
		signal?.throwIfAborted();
		const options = {
			token,
			language: i18n.language,
			spoilerLevel: context.spoilerLevel,
			referencesOnly: context.referencesOnly,
			userId: context.nextmoeUserId,
			proxyUrl: context.proxyUrl,
		};
		const lookupId = `${requestNamespace}-${++nextLookupId}`;
		const cancel = () => {
			void this.invoke<void>("metadata_cancel_lookup", { lookupId }).catch(
				() => {},
			);
		};
		signal?.addEventListener("abort", cancel, { once: true });
		try {
			const result = await invoke<T>("metadata_lookup", {
				source,
				operation,
				options,
				lookupId,
			});
			signal?.throwIfAborted();
			return result;
		} catch (error) {
			signal?.throwIfAborted();
			throw convertFailure(
				normalizeTauriError(error, { command: "metadata_lookup" }),
				source,
				operation,
			);
		} finally {
			signal?.removeEventListener("abort", cancel);
		}
	}

	search(
		source: SourceType,
		query: string,
		context: MetadataLookupContext = {},
		limit = DEFAULT_METADATA_SEARCH_LIMIT,
		token?: string,
	): Promise<GameMetadataDraft[]> {
		return this.lookup(
			source,
			{ action: "search", query, limit },
			context,
			token,
		);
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

	savePreferences(preferences: MetadataPreferences) {
		return invoke<void>("metadata_save_preferences", { preferences }).catch(
			(error) => {
				throw normalizeTauriError(error, {
					command: "metadata_save_preferences",
				});
			},
		);
	}
}

export const metadataService = new MetadataService();
