/**
 * @file 用户设置查询层
 * @description 使用 React Query 管理用户设置相关的数据获取和写入
 * @module src/hooks/queries/useSettings
 */

import {
	type QueryClient,
	queryOptions,
	useMutation,
	useQuery,
	useQueryClient,
} from "@tanstack/react-query";
import { useCallback } from "react";
import { fetchVndbCurrentUserProfile } from "@/metadata/api/vndb";
import { remoteQueryOptions, settingsKeys } from "@/providers/queryClient";
import { settingsService } from "@/services/invoke";
import { fetchBgmProfile } from "@/services/oauth/bgmAuthSession";
import { fetchHikarinagiProfile } from "@/services/oauth/hikarinagiAuthSession";
import { fetchNextmoeProfile } from "@/services/oauth/nextmoeAuthSession";
import { getOAuthSession } from "@/services/oauth/oauthSession";
import { getNetworkRequestContext } from "@/services/requestContext";
import type { LogLevel, OAuthProvider, UpdateSettingsParams } from "@/types";
import { saveDataKeys } from "./useSavedata";

export function useOAuthSession<P extends OAuthProvider>(
	source: P,
	options?: SettingsQueryOptions,
) {
	return useQuery({
		queryKey: settingsKeys.oauthSession(source),
		queryFn: () => getOAuthSession(source),
		enabled: options?.enabled,
		staleTime: 30_000,
		retry: false,
	});
}

export function useDevelopmentMode() {
	return useQuery({
		queryKey: settingsKeys.developmentMode(),
		queryFn: () => settingsService.isDevelopment(),
		staleTime: Number.POSITIVE_INFINITY,
	});
}

type SettingsQueryOptions = {
	enabled?: boolean;
};

export function useBgmCurrentUserProfile(token: string) {
	return useQuery({
		...bgmCurrentUserProfileQueryOptions(token),
		enabled: Boolean(token),
	});
}

export function useNextmoeCurrentUserProfile(token: string) {
	return useQuery({
		queryKey: settingsKeys.oauthProfileByToken("nextmoe", token),
		queryFn: ({ signal }) =>
			fetchNextmoeProfile(token, { ...getNetworkRequestContext(), signal }),
		enabled: Boolean(token),
		retry: false,
		...remoteQueryOptions,
		refetchOnWindowFocus: true,
		refetchOnReconnect: true,
	});
}

// ============================================================================
// Query Options - 内部复用的查询定义
// ============================================================================

function allSettingsQueryOptions() {
	return queryOptions({
		queryKey: settingsKeys.allSettings(),
		queryFn: () => settingsService.getAllSettings(),
	});
}

function bgmCurrentUserProfileQueryOptions(token: string) {
	return queryOptions({
		queryKey: settingsKeys.oauthProfileByToken("bgm", token),
		queryFn: ({ signal }) =>
			fetchBgmProfile(token, { ...getNetworkRequestContext(), signal }),
		...remoteQueryOptions,
		retry: false,
		refetchOnWindowFocus: true,
		refetchOnReconnect: true,
	});
}

function vndbCurrentUserProfileQueryOptions(token: string) {
	return queryOptions({
		queryKey: settingsKeys.vndbCurrentUserProfileByToken(token),
		queryFn: () =>
			fetchVndbCurrentUserProfile(token, getNetworkRequestContext()),
		...remoteQueryOptions,
	});
}

// ============================================================================
// Fetch Functions - 非组件 ts 文件使用
// ============================================================================

/**
 * 通过 React Query 统一获取设置
 * 非组件环境也应优先调用这里，以便复用缓存与失效策略
 */
export function fetchAllSettings(queryClient: QueryClient) {
	return queryClient.fetchQuery(allSettingsQueryOptions());
}

export function fetchBgmCurrentUserProfile(
	queryClient: QueryClient,
	token: string,
) {
	return queryClient.fetchQuery(bgmCurrentUserProfileQueryOptions(token));
}

export function fetchVndbCurrentUserProfileCached(
	queryClient: QueryClient,
	token: string,
) {
	return queryClient.fetchQuery(vndbCurrentUserProfileQueryOptions(token));
}

// ============================================================================
// Hooks - 组件使用
// ============================================================================

/**
 * 获取当前 VNDB Token 对应的用户资料
 */
export function useVndbCurrentUserProfile(options?: SettingsQueryOptions) {
	const { data: settings } = useAllSettings(options);
	const vndbToken = settings?.vndb_token ?? "";

	return useQuery({
		...vndbCurrentUserProfileQueryOptions(vndbToken),
		enabled: (options?.enabled ?? true) && Boolean(vndbToken),
	});
}

/**
 * 获取当前 Hikarinagi 用户资料
 */
export function useHikarinagiCurrentUserProfile(
	options?: SettingsQueryOptions,
) {
	const { data: auth } = useOAuthSession("hikarinagi", options);
	const token = auth?.access_token ?? "";

	return useQuery({
		queryKey: settingsKeys.oauthProfileByToken("hikarinagi", token),
		queryFn: ({ signal }) =>
			fetchHikarinagiProfile(token, { ...getNetworkRequestContext(), signal }),
		enabled: (options?.enabled ?? true) && Boolean(token),
		...remoteQueryOptions,
		retry: false,
		refetchOnWindowFocus: true,
		refetchOnReconnect: true,
	});
}

/**
 * 获取当前日志级别
 */
export function useLogLevel(options?: SettingsQueryOptions) {
	return useQuery({
		queryKey: settingsKeys.logLevel(),
		queryFn: () => settingsService.getLogLevel(),
		enabled: options?.enabled,
	});
}

/**
 * 获取所有设置
 */
export function useAllSettings(options?: SettingsQueryOptions) {
	return useQuery({
		...allSettingsQueryOptions(),
		enabled: options?.enabled,
	});
}

/**
 * 刷新所有设置缓存
 */
export function useRefreshSettings() {
	const queryClient = useQueryClient();

	return useCallback(
		() =>
			queryClient.invalidateQueries({
				queryKey: settingsKeys.allSettings(),
			}),
		[queryClient],
	);
}

// ============================================================================
// Mutations - 数据操作 hooks
// ============================================================================

/**
 * 设置日志级别
 */
export function useSetLogLevel() {
	const queryClient = useQueryClient();

	return useMutation({
		mutationFn: (level: LogLevel) => settingsService.setLogLevel(level),
		onSuccess: () => {
			queryClient.invalidateQueries({
				queryKey: settingsKeys.logLevel(),
			});
		},
	});
}

/**
 * 批量更新设置
 */
export function useUpdateSettings() {
	const queryClient = useQueryClient();

	return useMutation({
		mutationFn: (updates: UpdateSettingsParams) =>
			settingsService.updateSettings(updates),
		onSuccess: async (_data, updates) => {
			const invalidations = [
				queryClient.invalidateQueries({
					queryKey: settingsKeys.allSettings(),
				}),
			];

			if (updates.vndbToken !== undefined) {
				invalidations.push(
					queryClient.invalidateQueries({
						queryKey: settingsKeys.vndbCurrentUserProfile(),
					}),
				);
			}

			await Promise.all(invalidations);
		},
	});
}

/** 原子迁移存档备份目录并更新配置。 */
export function useChangeSavedataBackupRoot() {
	const queryClient = useQueryClient();

	return useMutation({
		mutationFn: ({ newPath }: { newPath: string }) =>
			settingsService.changeSavedataBackupRoot(newPath),
		onSuccess: () => {
			void Promise.all([
				queryClient.invalidateQueries({
					queryKey: settingsKeys.allSettings(),
				}),
				queryClient.invalidateQueries({
					queryKey: saveDataKeys.all,
				}),
			]);
		},
	});
}
