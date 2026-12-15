import {
	fetchBgmTokenStatus,
	fetchCurrentUserProfile,
} from "@/metadata/api/bgm";
import type { NetworkRequestContext } from "@/metadata/sourceAdapter";
import { queryClient, settingsKeys } from "@/providers/queryClient";
import { settingsService } from "@/services/invoke";
import type { BgmAuth } from "@/types";
import { fetchOAuthProfile, withOAuthSession } from "./oauthSession";

export function fetchBgmProfile(
	accessToken: string,
	context: NetworkRequestContext = {},
) {
	let expiresAt: number | undefined;
	return fetchOAuthProfile(
		"bgm",
		context.signal,
		async () => {
			const auth = queryClient.getQueryData<BgmAuth | null>(
				settingsKeys.oauthSession("bgm"),
			);
			const [profile, status] = await Promise.all([
				fetchCurrentUserProfile(accessToken, context),
				auth?.access_token === accessToken &&
				auth.expires_at == null &&
				!auth.refresh_token
					? fetchBgmTokenStatus(accessToken, context)
					: Promise.resolve(null),
			]);
			expiresAt = status?.expires ?? undefined;
			return profile;
		},
		(profile) =>
			settingsService.oauthUpdateProfile({
				source: "bgm",
				accessToken,
				profile: {
					username: profile.username,
					nickname: profile.nickname,
					expiresAt,
				},
			}),
	);
}
export function isBgmAuthExpiredError(error: unknown) {
	return error instanceof Error && error.name === "BgmAuthExpiredError";
}
export function withBgmAuth<T>(
	task: (token?: string) => Promise<T>,
	accessToken?: string,
) {
	return withOAuthSession("bgm", task, false, accessToken);
}
