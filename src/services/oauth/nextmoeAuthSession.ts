import { fetchNextmoeCurrentUserProfile } from "@/metadata/api/nextmoe";
import type { NetworkRequestContext } from "@/metadata/sourceAdapter";
import { settingsService } from "@/services/invoke";
import type { NextmoeAuth } from "@/types";
import { AppError } from "@/utils/errors";
import { fetchOAuthProfile, withOAuthSession } from "./oauthSession";

export function fetchNextmoeProfile(
	accessToken: string,
	context: NetworkRequestContext = {},
) {
	return fetchOAuthProfile(
		"nextmoe",
		context.signal,
		() => fetchNextmoeCurrentUserProfile(accessToken, context),
		(profile) =>
			settingsService.oauthUpdateProfile({
				source: "nextmoe",
				accessToken,
				profile,
			}),
	);
}
export function withNextmoeUserAuth<T>(
	task: (token: string, auth: NextmoeAuth) => Promise<T>,
): Promise<T> {
	return withOAuthSession("nextmoe", (token, auth) => {
		if (!token || !auth)
			throw new AppError({
				code: "nextmoe_auth_missing",
				message: "请先在账号设置中登录 Kungal (NextMoe)。",
			});
		return task(token, auth);
	});
}
export function withNextmoeAuth<T>(
	task: (token?: string, auth?: NextmoeAuth) => Promise<T>,
): Promise<T> {
	return withOAuthSession("nextmoe", task, true);
}
