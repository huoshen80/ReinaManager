/**
 * @file 用户设置服务
 * @description 封装所有用户设置相关的后端调用
 */

import type { SourcePriorityOverrides } from "@/metadata/data/displayPreferences";
import type {
	BgmAuth,
	HikarinagiAuth,
	LogLevel,
	OAuthCredentialsMap,
	OAuthExchangeRequest,
	OAuthProfileUpdate,
	OAuthProvider,
	OAuthSnapshot,
	SourceType,
	UpdateSettingsParams,
} from "@/types";
import { BaseService } from "./base";

export interface SharedPreferences {
	mixedEnabledSources: SourceType[];
	spoilerLevel: number;
	sourcePriorityOverrides: SourcePriorityOverrides;
	preferOriginalName: boolean;
	language: string;
	proxyUrl: string;
	bangumiEchEnabled: boolean;
}

export interface UserSettings {
	bgm_auth?: BgmAuth | null;
	hikarinagi_auth?: HikarinagiAuth | null;
	vndb_token?: string | null;
	save_root_path?: string | null;
	db_backup_path?: string | null;
	install_root_path?: string | null;
	le_path?: string | null;
	magpie_path?: string | null;
	default_le_launch: boolean;
	default_magpie: boolean;
}

export interface ProxyConfig {
	url: string;
}

export type SavedataBackupMigrationStatus = "completed" | "saved_with_warning";

export interface SavedataBackupMigrationFailure {
	source_path?: string | null;
	target_path?: string | null;
	message: string;
}

export interface SavedataBackupRootMigrationResult {
	status: SavedataBackupMigrationStatus;
	old_path?: string | null;
	new_path?: string | null;
	message: string;
	failures: SavedataBackupMigrationFailure[];
	residue_path?: string | null;
	cleaned_record_count: number;
}

class SettingsService extends BaseService {
	private developmentMode?: Promise<boolean>;

	getCliRevision() {
		return this.invoke<{ games: number; collections: number; stats: number }>(
			"get_cli_revision",
		);
	}

	isDevelopment(): Promise<boolean> {
		// 前端构建模式可能与 Tauri 不同，系统集成功能统一以后端环境为准。
		this.developmentMode ??= this.invoke<boolean>("is_development").catch(
			(error) => {
				this.developmentMode = undefined;
				throw error;
			},
		);
		return this.developmentMode;
	}

	/**
	 * 动态设置日志输出级别（不持久化）
	 */
	async setLogLevel(level: LogLevel): Promise<void> {
		return this.invoke<void>("set_reina_log_level", { level });
	}

	/**
	 * 获取当前日志输出级别
	 */
	async getLogLevel(): Promise<LogLevel> {
		return this.invoke<LogLevel>("get_reina_log_level");
	}

	/**
	 * 获取所有设置
	 */
	async getAllSettings(): Promise<UserSettings> {
		return this.invoke<UserSettings>("get_all_settings");
	}

	/**
	 * 批量更新设置
	 */
	async updateSettings(updates: UpdateSettingsParams): Promise<void> {
		return this.invoke<void>("update_settings", {
			data: updates,
		});
	}

	async changeSavedataBackupRoot(
		newPath: string,
	): Promise<SavedataBackupRootMigrationResult> {
		return this.invoke<SavedataBackupRootMigrationResult>(
			"change_savedata_backup_root",
			{ newPath },
		);
	}

	initializeSharedPreferences(legacy: SharedPreferences) {
		return this.invoke<SharedPreferences>("initialize_shared_preferences", {
			legacy,
		});
	}

	saveSharedPreferences(preferences: SharedPreferences) {
		return this.invoke<SharedPreferences>("save_shared_preferences", {
			preferences,
		});
	}

	/**
	 * 获取 Windows 系统代理启用状态
	 */
	async getSystemProxyStatus(): Promise<boolean> {
		return this.invoke<boolean>("get_system_proxy_status");
	}

	async oauthGetSession<P extends OAuthProvider>(
		source: P,
		rejectedAccessToken?: string,
		expectedGeneration?: number,
	): Promise<OAuthSnapshot<OAuthCredentialsMap[P]>> {
		return this.invoke("oauth_get_session", {
			source,
			rejectedAccessToken,
			expectedGeneration,
		});
	}
	async oauthLogout<P extends OAuthProvider>(
		source: P,
		generation?: number,
		accessToken?: string,
	): Promise<OAuthSnapshot<OAuthCredentialsMap[P]>> {
		return this.invoke("oauth_logout", { source, generation, accessToken });
	}

	async bgmOAuthLoginToken(
		accessToken: string,
	): Promise<OAuthSnapshot<BgmAuth>> {
		return this.invoke("bgm_oauth_login_token", { accessToken });
	}

	async oauthStartLogin(source: OAuthProvider): Promise<string> {
		return this.invoke("oauth_start_login", { source });
	}

	async oauthCancelLogin(source: OAuthProvider): Promise<void> {
		return this.invoke("oauth_cancel_login", { source });
	}

	async oauthExchangeCode<R extends OAuthExchangeRequest>(
		request: R,
	): Promise<OAuthSnapshot<OAuthCredentialsMap[R["source"]]>> {
		return this.invoke("oauth_exchange_code", { request });
	}

	async oauthUpdateProfile<R extends OAuthProfileUpdate>(
		request: R,
	): Promise<OAuthSnapshot<OAuthCredentialsMap[R["source"]]> | null> {
		return this.invoke("oauth_update_profile", { request });
	}
}

export const settingsService = new SettingsService();
