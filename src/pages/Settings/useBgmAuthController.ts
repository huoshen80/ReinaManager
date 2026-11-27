import { listen } from "@tauri-apps/api/event";
import { open as openurl } from "@tauri-apps/plugin-shell";
import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
	useBgmCurrentUserProfile,
	useOAuthSession,
} from "@/hooks/queries/useSettings";
import { snackbar } from "@/providers/snackBar";
import { settingsService } from "@/services/invoke";
import {
	fetchBgmProfile,
	isBgmAuthExpiredError,
	withBgmAuth,
} from "@/services/oauth/bgmAuthSession";
import {
	completeOAuthLogin,
	logoutOAuthSession,
	type OAuthCallbackPayload,
} from "@/services/oauth/oauthSession";
import { getNetworkRequestContext } from "@/services/requestContext";
import { isAbortError } from "@/utils/async";
import { toError } from "@/utils/errors";

let isBgmOAuthRunning = false;
let bgmOAuthAttemptId = 0;
let bgmOAuthUnlisteners: Array<() => void> = [];
const bgmOAuthStatusListeners = new Set<(isLoading: boolean) => void>();

function clearBgmOAuthListeners() {
	for (const unlisten of bgmOAuthUnlisteners) {
		unlisten();
	}
	bgmOAuthUnlisteners = [];
}

function notifyBgmOAuthStatus() {
	for (const listener of bgmOAuthStatusListeners) {
		listener(isBgmOAuthRunning);
	}
}

function isCurrentBgmOAuthAttempt(attemptId: number) {
	return isBgmOAuthRunning && attemptId === bgmOAuthAttemptId;
}

export function useBgmAuthController() {
	const { t } = useTranslation();
	const { data: bgmAuth, isLoading: isSettingsLoading } =
		useOAuthSession("bgm");
	const bgmToken = bgmAuth?.access_token ?? "";
	const { data: bgmProfile } = useBgmCurrentUserProfile(bgmToken);
	const [inputToken, setInputToken] = useState("");
	const [isOAuthLoading, setIsOAuthLoading] = useState(isBgmOAuthRunning);
	const [isCompletingAuth, setIsCompletingAuth] = useState(false);
	const [isSavingToken, setIsSavingToken] = useState(false);
	const isSavingTokenRef = useRef(false);

	useEffect(() => {
		setInputToken(bgmToken);
	}, [bgmToken]);

	useEffect(() => {
		bgmOAuthStatusListeners.add(setIsOAuthLoading);
		setIsOAuthLoading(isBgmOAuthRunning);
		return () => {
			bgmOAuthStatusListeners.delete(setIsOAuthLoading);
		};
	}, []);

	const handleOpenTokenPage = () => {
		openurl("https://next.bgm.tv/demo/access-token/create");
	};

	const handleSaveToken = async () => {
		const accessToken = inputToken.trim();
		if (accessToken === bgmToken || isSavingTokenRef.current) return;

		try {
			isSavingTokenRef.current = true;
			setIsSavingToken(true);
			if (!accessToken) {
				await logoutOAuthSession("bgm");
				return;
			}

			await completeOAuthLogin("bgm", () =>
				settingsService.bgmOAuthLoginToken(accessToken),
			);
			snackbar.success(
				t("pages.Settings.bgmTokenSettings.saveSuccess", "BGM Token 保存成功"),
			);
		} catch (error) {
			if (isAbortError(error)) return;
			console.error(error);
			snackbar.error(
				t(
					"pages.Settings.bgmTokenSettings.saveErrorWithDetail",
					"BGM Token 保存失败: {{error}}",
					{ error: toError(error).message },
				),
			);
		} finally {
			isSavingTokenRef.current = false;
			setIsSavingToken(false);
		}
	};

	const handleClearToken = async () => {
		setInputToken("");
		if (!bgmToken || isSavingTokenRef.current) return;

		try {
			isSavingTokenRef.current = true;
			setIsSavingToken(true);
			await logoutOAuthSession("bgm");
			snackbar.success(
				t("pages.Settings.bgmTokenSettings.logoutSuccess", "已退出 BGM 登录"),
			);
		} catch (error) {
			console.error(error);
			setInputToken(bgmToken);
			snackbar.error(
				t("pages.Settings.bgmTokenSettings.logoutError", "退出登录失败"),
			);
		} finally {
			isSavingTokenRef.current = false;
			setIsSavingToken(false);
		}
	};

	const handleOAuthLogin = useCallback(async () => {
		if (isBgmOAuthRunning) {
			snackbar.info(
				t(
					"pages.Settings.bgmTokenSettings.oauthWaiting",
					"请在浏览器中完成授权...",
				),
			);
			return;
		}

		const attemptId = ++bgmOAuthAttemptId;
		try {
			isBgmOAuthRunning = true;
			notifyBgmOAuthStatus();
			const authorizeUrl = await settingsService.oauthStartLogin("bgm");
			if (!isCurrentBgmOAuthAttempt(attemptId)) {
				await settingsService.oauthCancelLogin("bgm");
				return;
			}
			clearBgmOAuthListeners();
			const codeUnlisten = await listen<OAuthCallbackPayload>(
				"bgm-oauth-code",
				async (event) => {
					if (!isCurrentBgmOAuthAttempt(attemptId)) return;
					clearBgmOAuthListeners();
					try {
						await completeOAuthLogin("bgm", () =>
							settingsService.oauthExchangeCode({
								source: "bgm",
								code: event.payload.code,
							}),
						);
						if (!isCurrentBgmOAuthAttempt(attemptId)) return;
						snackbar.success(
							t(
								"pages.Settings.bgmTokenSettings.oauthSuccess",
								"Bangumi OAuth 登录成功",
							),
						);
					} catch (error) {
						if (isAbortError(error)) return;
						if (!isCurrentBgmOAuthAttempt(attemptId)) return;
						console.error(error);
						snackbar.error(
							t(
								"pages.Settings.bgmTokenSettings.oauthError",
								"OAuth 登录失败: {{error}}",
								{ error: toError(error).message },
							),
						);
					} finally {
						if (isCurrentBgmOAuthAttempt(attemptId)) {
							isBgmOAuthRunning = false;
							++bgmOAuthAttemptId;
							notifyBgmOAuthStatus();
						}
					}
				},
			);
			if (!isCurrentBgmOAuthAttempt(attemptId)) {
				codeUnlisten();
				await settingsService.oauthCancelLogin("bgm");
				return;
			}
			const errorUnlisten = await listen<string>("bgm-oauth-error", (event) => {
				if (!isCurrentBgmOAuthAttempt(attemptId)) return;
				clearBgmOAuthListeners();
				isBgmOAuthRunning = false;
				++bgmOAuthAttemptId;
				notifyBgmOAuthStatus();
				snackbar.error(
					t(
						"pages.Settings.bgmTokenSettings.oauthError",
						"OAuth 登录失败: {{error}}",
						{ error: event.payload },
					),
				);
			});
			if (!isCurrentBgmOAuthAttempt(attemptId)) {
				codeUnlisten();
				errorUnlisten();
				await settingsService.oauthCancelLogin("bgm");
				return;
			}
			bgmOAuthUnlisteners = [codeUnlisten, errorUnlisten];
			void openurl(authorizeUrl).catch(async (error) => {
				if (!isCurrentBgmOAuthAttempt(attemptId)) return;
				console.error(error);
				clearBgmOAuthListeners();
				const failedAttemptId = ++bgmOAuthAttemptId;
				await settingsService.oauthCancelLogin("bgm").catch((cancelError) => {
					console.error(cancelError);
				});
				if (failedAttemptId !== bgmOAuthAttemptId) return;
				isBgmOAuthRunning = false;
				notifyBgmOAuthStatus();
				snackbar.error(
					t(
						"pages.Settings.bgmTokenSettings.oauthStartError",
						"启动 OAuth 登录失败: {{error}}",
						{ error: toError(error).message },
					),
				);
			});
			snackbar.info(
				t(
					"pages.Settings.bgmTokenSettings.oauthWaiting",
					"请在浏览器中完成授权...",
				),
			);
		} catch (error) {
			if (!isCurrentBgmOAuthAttempt(attemptId)) {
				await settingsService.oauthCancelLogin("bgm").catch((cancelError) => {
					console.error(cancelError);
				});
				return;
			}
			console.error(error);
			clearBgmOAuthListeners();
			const failedAttemptId = ++bgmOAuthAttemptId;
			await settingsService.oauthCancelLogin("bgm").catch((cancelError) => {
				console.error(cancelError);
			});
			if (failedAttemptId !== bgmOAuthAttemptId) return;
			isBgmOAuthRunning = false;
			notifyBgmOAuthStatus();
			snackbar.error(
				t(
					"pages.Settings.bgmTokenSettings.oauthStartError",
					"启动 OAuth 登录失败: {{error}}",
					{ error: toError(error).message },
				),
			);
		}
	}, [t]);

	const handleCancelOAuth = useCallback(async () => {
		if (!isBgmOAuthRunning) return;

		const cancelAttemptId = ++bgmOAuthAttemptId;
		clearBgmOAuthListeners();
		try {
			await settingsService.oauthCancelLogin("bgm");
			if (cancelAttemptId !== bgmOAuthAttemptId) return;
			snackbar.info(
				t(
					"pages.Settings.bgmTokenSettings.oauthCancelled",
					"BGM OAuth 登录已取消",
				),
			);
		} catch (error) {
			if (cancelAttemptId !== bgmOAuthAttemptId) return;
			console.error(error);
			snackbar.error(
				t(
					"pages.Settings.bgmTokenSettings.oauthCancelError",
					"取消 BGM OAuth 登录失败: {{error}}",
					{ error: toError(error).message },
				),
			);
		} finally {
			if (cancelAttemptId === bgmOAuthAttemptId) {
				isBgmOAuthRunning = false;
				++bgmOAuthAttemptId;
				notifyBgmOAuthStatus();
			}
		}
	}, [t]);

	const handleCompleteAuth = useCallback(async () => {
		if (!bgmAuth?.access_token) return;
		try {
			setIsCompletingAuth(true);

			await withBgmAuth(
				() => fetchBgmProfile(bgmAuth.access_token, getNetworkRequestContext()),
				bgmAuth.access_token,
			);
			snackbar.success(
				t(
					"pages.Settings.bgmTokenSettings.tokenStatusSuccess",
					"授权信息已更新",
				),
			);
		} catch (error) {
			if (isBgmAuthExpiredError(error)) return;
			console.error(error);
			snackbar.error(
				t(
					"pages.Settings.bgmTokenSettings.tokenStatusError",
					"无法查询 Token 状态: {{error}}",
					{ error: toError(error).message },
				),
			);
		} finally {
			setIsCompletingAuth(false);
		}
	}, [bgmAuth, t]);

	const handleLogout = useCallback(async () => {
		try {
			await logoutOAuthSession("bgm");
			setInputToken("");
			snackbar.success(
				t("pages.Settings.bgmTokenSettings.logoutSuccess", "已退出 BGM 登录"),
			);
		} catch (error) {
			console.error(error);
			snackbar.error(
				t("pages.Settings.bgmTokenSettings.logoutError", "退出登录失败"),
			);
		}
	}, [t]);

	return {
		bgmAuth: bgmAuth
			? {
					...bgmAuth,
					username: bgmProfile?.username ?? bgmAuth.username,
					nickname: bgmProfile?.nickname ?? bgmAuth.nickname,
				}
			: bgmAuth,
		isSettingsLoading,
		inputToken,
		isOAuthLoading,
		isCompletingAuth,
		isSavingToken,
		setInputToken,
		handleOpenTokenPage,
		handleSaveToken,
		handleClearToken,
		handleOAuthLogin,
		handleCancelOAuth,
		handleCompleteAuth,
		handleLogout,
	};
}
