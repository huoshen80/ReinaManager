import { useCallback } from "react";
import { useStore } from "@/store/appStore";
import { getImageCandidates } from "@/utils/image";

export function useProxyImageUrlResolver() {
	const proxyUrl = useStore((state) => state.proxyConfig.url);
	const isSystemProxyActive = useStore((state) => state.isSystemProxyActive);

	return useCallback(
		(imageUrl: string | null | undefined): string | undefined => {
			if (!imageUrl) return undefined;
			return getImageCandidates(imageUrl, proxyUrl, isSystemProxyActive)[0];
		},
		[proxyUrl, isSystemProxyActive],
	);
}
