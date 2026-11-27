import { QueryClient } from "@tanstack/react-query";
import type { OAuthProvider } from "@/types";
import { isAbortError } from "@/utils/async";
import { ApiRateLimitError, AppError } from "@/utils/errors";

export const settingsKeys = {
	all: ["settings"] as const,
	allSettings: () => [...settingsKeys.all, "allSettings"] as const,
	oauthProfile: (source: OAuthProvider) =>
		[...settingsKeys.all, "oauthProfile", source] as const,
	oauthProfileByToken: (source: OAuthProvider, token: string) =>
		[...settingsKeys.oauthProfile(source), token] as const,
	vndbCurrentUserProfile: () =>
		[...settingsKeys.all, "vndbCurrentUserProfile"] as const,
	vndbCurrentUserProfileByToken: (token: string) =>
		[...settingsKeys.vndbCurrentUserProfile(), token] as const,
	logLevel: () => [...settingsKeys.all, "logLevel"] as const,
	developmentMode: () => [...settingsKeys.all, "developmentMode"] as const,
	oauthSession: (source: OAuthProvider) =>
		[...settingsKeys.all, "oauthSession", source] as const,
};

export const LOCAL_QUERY_STALE_TIME = Number.POSITIVE_INFINITY;
export const LOCAL_QUERY_GC_TIME = Number.POSITIVE_INFINITY;
export const REMOTE_QUERY_STALE_TIME = 5 * 60_000;
export const REMOTE_QUERY_GC_TIME = 30 * 60_000;

export const remoteQueryOptions = {
	staleTime: REMOTE_QUERY_STALE_TIME,
	gcTime: REMOTE_QUERY_GC_TIME,
};

export const queryClient = new QueryClient({
	defaultOptions: {
		queries: {
			staleTime: LOCAL_QUERY_STALE_TIME,
			gcTime: LOCAL_QUERY_GC_TIME,
			// HTTP 与 OAuth 入口已决定是否重试，查询层不再重复慢超时或限流请求。
			retry: (failureCount, error) =>
				failureCount < 1 &&
				!isAbortError(error) &&
				!(error instanceof ApiRateLimitError) &&
				!(
					error instanceof AppError &&
					(error.code.startsWith("http_") ||
						error.context?.command === "oauth_get_session")
				),
			refetchOnWindowFocus: false,
			refetchOnReconnect: false,
		},
	},
});

// 索引包含 Map 和指向主缓存的数组引用，二次结构共享会破坏 rawList 的引用契约。
queryClient.setQueryDefaults(["games", "index"], { structuralSharing: false });
