import { fetchHikarinagiCurrentUserProfile } from "@/metadata/api/hikarinagi";
import type { NetworkRequestContext } from "@/metadata/sourceAdapter";
import { settingsService } from "@/services/invoke";
import type { HikarinagiAuth } from "@/types";
import { fetchOAuthProfile, withOAuthSession } from "./oauthSession";

export function fetchHikarinagiProfile(
	accessToken: string,
	context: NetworkRequestContext = {},
) {
	return fetchOAuthProfile(
		"hikarinagi",
		context.signal,
		() => fetchHikarinagiCurrentUserProfile(accessToken, context),
		(profile) =>
			settingsService.oauthUpdateProfile({
				source: "hikarinagi",
				accessToken,
				profile: { userId: profile.id, name: profile.name },
			}),
	);
}
export function isHikarinagiAuthExpiredError(error: unknown) {
	return error instanceof Error && error.name === "HikarinagiAuthExpiredError";
}
export function withHikarinagiAuth<T>(
	task: (token?: string, auth?: HikarinagiAuth) => Promise<T>,
) {
	return withOAuthSession("hikarinagi", task);
}
export function hasHikarinagiScope(
	auth: HikarinagiAuth | null | undefined,
	requiredScope: string,
) {
	return new Set(auth?.scope?.split(/\s+/).filter(Boolean) ?? []).has(
		requiredScope,
	);
}
