/**
 * @file HTTP 请求工具
 * @description 基于 Axios 和 Tauri HTTP 的请求工具，支持浏览器和 Tauri 环境的 HTTP 请求。
 * @module src/metadata/api/http
 * @author ReinaManager
 * @copyright AGPL-3.0
 *
 * 主要导出：
 * - createHttp：创建带拦截器的 Axios 实例
 * - tauriHttp：Tauri HTTP 客户端实例
 * - 默认导出 http：全局 HTTP 实例
 *
 * 依赖：
 * - axios
 * - @tauri-apps/plugin-http
 */

import { fetch as tauriFetch } from "@tauri-apps/plugin-http";
import { createAbortableRunner } from "@/utils/async";
import {
	ApiRateLimitError,
	AppError,
	HttpResponseError,
	toError,
} from "@/utils/errors";
import {
	type ApiRateLimitedRequestOptions,
	createApiRateLimitRequest,
	getRetryAfterMs,
	handleApiRateLimited,
	markApiRequestSucceeded,
	readApiResponseCode,
	scheduleApiRequest,
} from "./rateLimit";

// 与 Rust 公共 HTTP 保持相同的次数、退避与总网络预算。
const REQUEST_BUDGET_MS = 15_000;
const RETRY_DELAY_MS = 500;

const LOCAL_PROXY_BYPASS =
	"localhost,127.0.0.0/8,::1,0.0.0.0,10.0.0.0/8,172.16.0.0/12,192.168.0.0/16,169.254.0.0/16,fc00::/7,fe80::/10,.local";

export interface TauriHttpOptions {
	headers?: Record<string, string>;
	params?: Record<string, unknown>;
	// GET 默认启用；查询型 POST 需显式启用，写操作不能重放。
	allowRetry?: boolean;
	rateLimit?: ApiRateLimitedRequestOptions;
	signal?: AbortSignal;
	responseType?: "json" | "text";
	proxyUrl?: string;
}

export type NetworkRequestContext = Pick<
	TauriHttpOptions,
	"proxyUrl" | "signal"
>;

interface TauriHttpResponse<T = unknown> {
	data: T;
	status: number;
	statusText: string;
	headers: [string, string][];
}

function buildUrlWithParams(
	url: string,
	params?: Record<string, unknown>,
): string {
	if (!params) {
		return url;
	}

	const searchParams = new URLSearchParams();
	for (const [key, value] of Object.entries(params)) {
		if (value !== undefined && value !== null) {
			searchParams.append(key, String(value));
		}
	}

	const queryString = searchParams.toString();
	if (!queryString) {
		return url;
	}

	return `${url}${url.includes("?") ? "&" : "?"}${queryString}`;
}

async function parseTauriResponse<T>(
	response: Response,
	method: string,
	url: string,
): Promise<T> {
	const text = await response.text();
	if (!text) {
		return null as T;
	}

	try {
		return JSON.parse(text) as T;
	} catch (error) {
		throw new AppError({
			code: "http_response_parse_failed",
			message: `Failed to parse HTTP response: ${method} ${url}`,
			cause: toError(error, "Failed to parse HTTP response"),
		});
	}
}

async function waitForHttpRetry(ms: number, signal?: AbortSignal) {
	const { controller, withAbort } = createAbortableRunner();
	const onAbort = () => controller.abort();
	signal?.addEventListener("abort", onAbort, { once: true });
	if (signal?.aborted) onAbort();
	let timer: ReturnType<typeof setTimeout> | undefined;
	try {
		await withAbort(
			new Promise<void>((resolve) => {
				timer = setTimeout(resolve, ms);
			}),
		);
	} finally {
		clearTimeout(timer);
		signal?.removeEventListener("abort", onAbort);
	}
}

function isTransientHttpError(error: unknown) {
	if (error instanceof HttpResponseError)
		return [408, 500, 502, 503, 504].includes(error.status);
	if (!(error instanceof AppError) || error.code !== "http_transport_failed")
		return false;
	// 插件可能只给出笼统的发送失败，读取请求允许在总预算内再试一次。
	return (
		!/cancel|aborted|certificate|dns/i.test(error.message) &&
		/error sending request|error decoding response body|error reading a body|connection reset|unexpected eof|networkerror|failed to fetch|timeout|timed out|tls|handshake/i.test(
			error.message,
		)
	);
}

async function requestTauriHttp<T>(
	method: "GET" | "POST" | "PATCH" | "PUT",
	url: string,
	options?: TauriHttpOptions,
	data?: unknown,
): Promise<TauriHttpResponse<T>> {
	const fullUrl = buildUrlWithParams(url, options?.params);
	const rateLimitRequest = options?.rateLimit
		? createApiRateLimitRequest(options.rateLimit)
		: undefined;

	const fetchResponse = (signal: AbortSignal) => {
		const proxyUrl = options?.proxyUrl?.trim();
		const proxyOption = proxyUrl
			? {
					all: {
						url: proxyUrl,
						noProxy: LOCAL_PROXY_BYPASS,
					},
				}
			: undefined;

		if (import.meta.env.DEV) {
			console.log(`[TauriHTTP] ${method} ${fullUrl}`, {
				headers: options?.headers
					? Object.fromEntries(
							Object.entries(options.headers).map(([key, value]) => [
								key,
								/authorization|cookie|api[-_]?key/i.test(key)
									? "[REDACTED]"
									: value,
							]),
						)
					: undefined,
				body: data,
				proxy: proxyOption,
			});
		}

		const headers = new Headers(options?.headers);
		if (method !== "GET" && !headers.has("Content-Type")) {
			headers.set("Content-Type", "application/json");
		}
		// 配合 unsafe-headers，用空值移除插件自动添加的 WebView Origin，避免原生请求被跨域校验拒绝。
		if (!headers.has("Origin")) {
			headers.set("Origin", "");
		}

		return tauriFetch(fullUrl, {
			method,
			headers,
			body:
				method === "GET" || data === undefined
					? undefined
					: JSON.stringify(data),
			signal,
			connectTimeout: 10000,
			proxy: proxyOption,
		});
	};

	let attempt = 0;
	let transientRetryUsed = false;
	let remainingBudgetMs = REQUEST_BUDGET_MS;
	let retryAfterMs = 0;
	const executeRequest = async (
		signal: AbortSignal,
	): Promise<TauriHttpResponse<T>> => {
		if (signal.aborted) throw new DOMException("Aborted", "AbortError");
		const response = await fetchResponse(signal);
		retryAfterMs = getRetryAfterMs(response.headers) ?? 0;
		let parsedData: T | undefined;
		let errorBody: unknown;
		if (response.ok) {
			parsedData =
				options?.responseType === "text"
					? ((await response.text()) as T)
					: await parseTauriResponse<T>(response, method, fullUrl);
		} else {
			errorBody = await response.json().catch(() => undefined);
		}
		if (signal.aborted) throw new DOMException("Aborted", "AbortError");
		if (rateLimitRequest) {
			const policy = rateLimitRequest.options;
			const body = response.ok ? parsedData : errorBody;
			const reason =
				policy.classifyResponse?.(response.status, body) ??
				(response.status === 429 ? "rate_limited" : undefined);
			if (reason) {
				const handling = handleApiRateLimited(
					rateLimitRequest,
					response.headers,
					attempt,
					reason,
				);
				if (import.meta.env.DEV) {
					console.warn("[TauriHTTP Rate Limited]", {
						source: policy.source,
						responseStatus: response.status,
						responseCode: readApiResponseCode(body),
						retryAfter: response.headers.get("Retry-After"),
						rateLimit: response.headers.get("RateLimit"),
						rateLimitReset: response.headers.get("X-RateLimit-Reset"),
						rateLimitPolicy: response.headers.get("RateLimit-Policy"),
						reason,
						status: handling.status,
						attempt,
						retryAt: handling.retryAt,
						retryAtSource: handling.retryAtSource,
						backoffUntil: handling.backoffUntil,
					});
				}
				throw new ApiRateLimitError({ source: policy.source, ...handling });
			}
		}
		if (!response.ok) {
			throw new HttpResponseError({
				method,
				url: fullUrl,
				status: response.status,
				statusText: response.statusText,
				body: errorBody,
			});
		}
		if (rateLimitRequest) markApiRequestSucceeded(rateLimitRequest);
		if (import.meta.env.DEV) console.log("[TauriHTTP Response]", parsedData);
		return {
			data: parsedData as T,
			status: response.status,
			statusText: response.statusText,
			headers: Array.from(response.headers.entries()),
		};
	};

	const executeAttempt = async (): Promise<TauriHttpResponse<T>> => {
		const attemptStartedAt = performance.now();
		retryAfterMs = 0;
		const { controller, withAbort } = createAbortableRunner();
		const onAbort = () => controller.abort();
		options?.signal?.addEventListener("abort", onAbort, { once: true });
		if (options?.signal?.aborted) onAbort();
		let timedOut = false;
		const timer = setTimeout(() => {
			timedOut = true;
			controller.abort();
		}, remainingBudgetMs);
		try {
			return await withAbort(executeRequest(controller.signal));
		} catch (error) {
			if (options?.signal?.aborted)
				throw new DOMException("Aborted", "AbortError");
			if (timedOut)
				throw new AppError({
					code: "http_request_timeout",
					message: `HTTP request timed out: ${method} ${fullUrl}`,
					cause: error,
				});
			if (error instanceof AppError) throw error;
			throw new AppError({
				code: "http_transport_failed",
				message: toError(error).message,
				cause: error,
			});
		} finally {
			remainingBudgetMs -= performance.now() - attemptStartedAt;
			clearTimeout(timer);
			options?.signal?.removeEventListener("abort", onAbort);
		}
	};

	while (true) {
		try {
			return rateLimitRequest
				? await scheduleApiRequest(
						rateLimitRequest,
						executeAttempt,
						options?.signal,
					)
				: await executeAttempt();
		} catch (error) {
			if (error instanceof ApiRateLimitError && error.status === "retrying") {
				attempt += 1;
				remainingBudgetMs = REQUEST_BUDGET_MS;
				continue;
			}
			const retryAllowed =
				method === "GET"
					? options?.allowRetry !== false
					: method === "POST" && options?.allowRetry === true;
			const delayMs = Math.max(RETRY_DELAY_MS, retryAfterMs);
			if (
				retryAllowed &&
				!transientRetryUsed &&
				!options?.signal?.aborted &&
				delayMs < remainingBudgetMs &&
				isTransientHttpError(error)
			) {
				transientRetryUsed = true;
				if (import.meta.env.DEV)
					console.warn("[TauriHTTP Retry]", method, new URL(fullUrl).hostname, {
						delayMs,
					});
				remainingBudgetMs -= delayMs;
				await waitForHttpRetry(delayMs, options?.signal);
				continue;
			}
			if (import.meta.env.DEV)
				console.error("[TauriHTTP Failed]", method, error);
			throw error;
		}
	}
}

/**
 * Tauri HTTP 客户端
 * 使用 Tauri 的原生 HTTP 请求，可以绕过浏览器限制，支持自定义 User-Agent
 */
export const tauriHttp = {
	/**
	 * 发送 GET 请求
	 * @param url 请求 URL
	 * @param options 请求选项，包含 headers 和 params 等
	 * @returns Promise<TauriHttpResponse<T>> 响应数据
	 */
	async get<T = unknown>(url: string, options?: TauriHttpOptions) {
		return requestTauriHttp<T>("GET", url, options);
	},

	async getText(url: string, options?: TauriHttpOptions) {
		return requestTauriHttp<string>("GET", url, {
			...options,
			responseType: "text",
		});
	},

	/**
	 * 发送 POST 请求
	 * @param url 请求 URL
	 * @param data 请求体数据
	 * @param options 请求选项，包含 headers 等
	 * @returns Promise<TauriHttpResponse<T>> 响应数据
	 */
	async post<T = unknown>(
		url: string,
		data?: unknown,
		options?: TauriHttpOptions,
	) {
		return requestTauriHttp<T>("POST", url, options, data);
	},

	/**
	 * 发送 PATCH 请求
	 * @param url 请求 URL
	 * @param data 请求体数据
	 * @param options 请求选项，包含 headers 等
	 * @returns Promise<TauriHttpResponse<T>> 响应数据
	 */
	async patch<T = unknown>(
		url: string,
		data?: unknown,
		options?: TauriHttpOptions,
	) {
		return requestTauriHttp<T>("PATCH", url, options, data);
	},

	async put<T = unknown>(
		url: string,
		data?: unknown,
		options?: TauriHttpOptions,
	) {
		return requestTauriHttp<T>("PUT", url, options, data);
	},
};

/**
 * 默认导出基于 Tauri 插件的 HTTP 客户端实例
 */
export default tauriHttp;
