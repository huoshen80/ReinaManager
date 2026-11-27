import { isTauri } from "@tauri-apps/api/core";
import i18next from "i18next";
import { queryClient, settingsKeys } from "@/providers/queryClient";
import { snackbar } from "@/providers/snackBar";
import { settingsService, type UserSettings } from "@/services/invoke";
import type {
	OAuthCredentialsMap,
	OAuthProvider,
	OAuthSnapshot,
} from "@/types";
import { isAbortError } from "@/utils/async";
import { AppError, isHttpStatusFromHost, toError } from "@/utils/errors";

export interface OAuthCallbackPayload {
	code: string;
	code_verifier?: string;
}
export function nowUnixSeconds() {
	return Math.floor(Date.now() / 1000);
}

const versions = new Map<
	OAuthProvider,
	{ generation: number; revision: number }
>();
const notified = new Map<OAuthProvider, number>();
const providers = ["bgm", "hikarinagi", "nextmoe"] as const;
const hosts = {
	bgm: ["api.bgm.tv", "bgm.tv"],
	hikarinagi: ["api.hikarinagi.org"],
	nextmoe: ["api.nextmoe.dev"],
};
const labels = { bgm: "Bgm", hikarinagi: "Hikarinagi", nextmoe: "Nextmoe" };

function expiredError(source: OAuthProvider, cause?: unknown) {
	const message =
		source === "bgm"
			? i18next.t(
					"pages.Settings.bgmTokenSettings.reloginRequired",
					"Bangumi 登录已失效，请重新登录。",
				)
			: source === "hikarinagi"
				? i18next.t(
						"pages.Settings.hikarinagiAuth.reloginRequired",
						"Hikarinagi 登录已失效，请重新登录。",
					)
				: i18next.t(
						"pages.Settings.nextmoeAuth.reloginRequired",
						"Kungal (NextMoe) 登录已失效，请重新登录。",
					);
	return new AppError({
		code: `${source}_auth_expired`,
		name: `${labels[source]}AuthExpiredError`,
		message,
		cause,
	});
}

function accept<P extends OAuthProvider>(
	source: P,
	snapshot: OAuthSnapshot<OAuthCredentialsMap[P]>,
): OAuthSnapshot<OAuthCredentialsMap[P]> {
	const current = versions.get(source);
	if (current && current.revision > snapshot.revision) {
		if (current.generation !== snapshot.generation)
			throw new DOMException("OAuth session changed", "AbortError");
		return {
			...snapshot,
			...current,
			auth:
				queryClient.getQueryData<OAuthCredentialsMap[P] | null>(
					settingsKeys.oauthSession(source),
				) ?? null,
		};
	}
	if (current && current.generation !== snapshot.generation)
		queryClient.removeQueries({ queryKey: settingsKeys.oauthProfile(source) });
	versions.set(source, {
		generation: snapshot.generation,
		revision: snapshot.revision,
	});
	queryClient.setQueryData(settingsKeys.oauthSession(source), snapshot.auth);
	const settings = queryClient.getQueryData<UserSettings>(
		settingsKeys.allSettings(),
	);
	if (settings && source !== "nextmoe") {
		queryClient.setQueryData(settingsKeys.allSettings(), {
			...settings,
			[`${source}_auth`]: snapshot.auth,
		});
	}
	if (snapshot.expired && notified.get(source) !== snapshot.generation) {
		notified.set(source, snapshot.generation);
		snackbar.error(expiredError(source).message);
	}
	return snapshot;
}

async function load<P extends OAuthProvider>(
	source: P,
	rejectedAccessToken?: string,
	expectedGeneration?: number,
) {
	return accept(
		source,
		await settingsService.oauthGetSession(
			source,
			rejectedAccessToken,
			expectedGeneration,
		),
	);
}

export async function getOAuthSession<P extends OAuthProvider>(source: P) {
	if (!isTauri()) return null;
	return (await load(source)).auth;
}

export async function completeOAuthLogin<P extends OAuthProvider>(
	source: P,
	exchange: () => Promise<OAuthSnapshot<OAuthCredentialsMap[P]>>,
) {
	return accept(source, await exchange()).auth;
}

export async function logoutOAuthSession(source: OAuthProvider) {
	accept(source, await settingsService.oauthLogout(source));
}

// 请求属于取得快照时的账号；成功和失败都在同一处检查会话归属。
async function inSession<T>(
	source: OAuthProvider,
	snapshot: OAuthSnapshot,
	task: () => Promise<T>,
) {
	const assertCurrent = () => {
		if (versions.get(source)?.generation !== snapshot.generation)
			throw new DOMException("OAuth session changed", "AbortError");
	};
	assertCurrent();
	try {
		return await task();
	} finally {
		assertCurrent();
	}
}

export async function withOAuthSession<P extends OAuthProvider, T>(
	source: P,
	task: (token?: string, auth?: OAuthCredentialsMap[P]) => Promise<T>,
	publicFallback = false,
	expectedAccessToken?: string,
): Promise<T> {
	let snapshot: OAuthSnapshot<OAuthCredentialsMap[P]>;
	try {
		snapshot = await load(source, undefined, versions.get(source)?.generation);
	} catch (error) {
		if (isAbortError(error) || !publicFallback) throw error;
		return task();
	}
	if (
		expectedAccessToken &&
		expectedAccessToken !== snapshot.auth?.access_token
	)
		throw new DOMException("OAuth session changed", "AbortError");
	return inSession(source, snapshot, async () => {
		const auth = snapshot.auth;
		if (!auth) return task();
		try {
			return await task(auth.access_token, auth);
		} catch (error) {
			if (versions.get(source)?.generation !== snapshot.generation)
				throw new DOMException("OAuth session changed", "AbortError");
			const unauthorized = hosts[source].some((host) =>
				isHttpStatusFromHost(error, 401, host),
			);
			if (!unauthorized) {
				if (
					publicFallback &&
					hosts[source].some((host) => isHttpStatusFromHost(error, 403, host))
				)
					return task();
				throw error;
			}
			let refreshed: OAuthSnapshot<OAuthCredentialsMap[P]>;
			try {
				refreshed = await load(source, auth.access_token, snapshot.generation);
			} catch (refreshError) {
				if (isAbortError(refreshError) || !publicFallback) throw refreshError;
				return task();
			}
			if (!refreshed.auth) {
				if (publicFallback) return task();
				throw expiredError(source, error);
			}
			try {
				return await task(refreshed.auth.access_token, refreshed.auth);
			} catch (retryError) {
				if (
					!hosts[source].some((host) =>
						isHttpStatusFromHost(retryError, 401, host),
					)
				) {
					if (
						publicFallback &&
						hosts[source].some((host) =>
							isHttpStatusFromHost(retryError, 403, host),
						)
					)
						return task();
					throw retryError;
				}
				accept(
					source,
					await settingsService.oauthLogout(
						source,
						snapshot.generation,
						refreshed.auth.access_token,
					),
				);
				if (publicFallback) return task();
				throw expiredError(source, retryError);
			}
		}
	});
}

export async function fetchOAuthProfile<P extends OAuthProvider, T>(
	source: P,
	signal: AbortSignal | undefined,
	request: () => Promise<T>,
	save: (profile: T) => Promise<OAuthSnapshot<OAuthCredentialsMap[P]> | null>,
) {
	let stage = "request";
	try {
		const profile = await request();
		signal?.throwIfAborted();
		stage = "persist";
		const saved = await save(profile);
		if (saved === null)
			throw new DOMException("OAuth session changed", "AbortError");
		accept(source, saved);
		return profile;
	} catch (error) {
		if (!signal?.aborted && !isAbortError(error))
			console.warn(`${source} profile failed`, {
				stage,
				error: toError(error).message,
			});
		throw error;
	}
}

export function initOAuthSessions() {
	if (!isTauri()) return () => {};
	let checking = false;
	const check = async () => {
		if (checking) return;
		checking = true;
		try {
			await Promise.all(
				providers.map(async (source) => {
					try {
						await getOAuthSession(source);
					} catch (error) {
						if (!isAbortError(error))
							console.warn(
								`${source} OAuth 刷新检查失败`,
								toError(error).message,
							);
					}
				}),
			);
		} finally {
			checking = false;
		}
	};
	void check();
	const timer = window.setInterval(() => void check(), 60_000);
	const onFocus = () => void check();
	window.addEventListener("focus", onFocus);
	return () => {
		window.clearInterval(timer);
		window.removeEventListener("focus", onFocus);
	};
}
