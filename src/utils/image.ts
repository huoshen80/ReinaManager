import { isTauri } from "@tauri-apps/api/core";
import { buildTauriProtocolUrl } from "@/utils/tauriProtocol";

export const BANGUMI_IMAGE_HOST = "lain.bgm.tv";
export const VNDB_IMAGE_HOST = "t.vndb.org";
export const BANGUMI_IMAGE_PROXY_PREFIX = "https://imagesp.yurari.moe/bangumi/";
export const VNDB_IMAGE_PROXY_PREFIX = "https://imagesp.yurari.moe/vndb/";
const HIKARINAGI_IMAGE_HOST = "images.yurari.moe";
const IMAGE_MIRROR_HOST = "https://imgproxy.huoshen80.top";

export function getProxyCacheKey(proxyUrl: string): string {
	let hash = 2166136261;
	for (let index = 0; index < proxyUrl.length; index += 1) {
		hash ^= proxyUrl.charCodeAt(index);
		hash = Math.imul(hash, 16777619);
	}
	return (hash >>> 0).toString(36);
}

export function buildProxyImageUrl(imageUrl: string, proxyUrl: string): string {
	const params = new URLSearchParams({
		url: imageUrl,
		proxy: getProxyCacheKey(proxyUrl),
	});
	return buildTauriProtocolUrl("reina-image", "/", params);
}

function canUseBackendProxy(parsed: URL, proxyUrl?: string | null): boolean {
	return (
		Boolean(proxyUrl?.trim()) &&
		isTauri() &&
		parsed.hostname !== "localhost" &&
		!parsed.hostname.endsWith(".localhost")
	);
}

export function getBackendProxyImageUrl(
	imageUrl: string,
	proxyUrl?: string | null,
): string | undefined {
	let parsed: URL;
	try {
		parsed = new URL(imageUrl);
	} catch {
		return undefined;
	}

	if (
		!["http:", "https:"].includes(parsed.protocol) ||
		!canUseBackendProxy(parsed, proxyUrl) ||
		!proxyUrl
	) {
		return undefined;
	}

	return buildProxyImageUrl(imageUrl, proxyUrl);
}

/**
 * 针对外部图片 URL 构建按优先级排序的候选加载列表（用于 WebView2 原生直连与 fallback 重试）。
 *
 * 优先级策略：
 * Bangumi 有代理时优先原站，VNDB 始终优先镜像。
 * 配置应用代理后，从第一个候选开始就由后端通过代理加载。
 */
export function getImageCandidates(
	imageUrl: string | null | undefined,
	proxyUrl?: string | null,
	isSystemProxyActive?: boolean,
): string[] {
	if (!imageUrl) return [];

	let parsed: URL;
	try {
		parsed = new URL(imageUrl);
	} catch {
		// 非合法 URL（如本地路径、相对路径或 data URI 等），直接返回原字符串
		return [imageUrl];
	}

	if (!["http:", "https:"].includes(parsed.protocol)) {
		return [imageUrl];
	}

	const hostname = parsed.hostname;
	const candidates: string[] = [];
	const hasEffectiveProxy =
		Boolean(proxyUrl?.trim()) || Boolean(isSystemProxyActive);

	if (hostname === BANGUMI_IMAGE_HOST) {
		const mirrorUrl = `${BANGUMI_IMAGE_PROXY_PREFIX}${imageUrl}`;
		const secondaryMirrorUrl = `${IMAGE_MIRROR_HOST}/bangumi/${imageUrl}`;
		if (hasEffectiveProxy) {
			candidates.push(imageUrl, mirrorUrl, secondaryMirrorUrl);
		} else {
			candidates.push(mirrorUrl, secondaryMirrorUrl, imageUrl);
		}
	} else if (hostname === VNDB_IMAGE_HOST) {
		const mirrorUrl = `${VNDB_IMAGE_PROXY_PREFIX}${imageUrl}`;
		candidates.push(
			mirrorUrl,
			`${IMAGE_MIRROR_HOST}/vndb/${imageUrl}`,
			imageUrl,
		);
	} else if (hostname === HIKARINAGI_IMAGE_HOST) {
		candidates.push(
			imageUrl,
			`${IMAGE_MIRROR_HOST}${parsed.pathname}${parsed.search}`,
		);
	} else {
		candidates.push(imageUrl);
	}

	return candidates.map(
		(candidate) => getBackendProxyImageUrl(candidate, proxyUrl) ?? candidate,
	);
}
