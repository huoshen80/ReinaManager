import type { InsertGameParams } from "@/types";
import { type GameId, parseEntityId, type TaskId } from "@/types/identity";
import { BaseService } from "./base";

export type TaskStatus =
	| "pending"
	| "running"
	| "paused"
	| "completed"
	| "failed"
	| "cancelled";

export type GameInstallStage =
	| "downloading"
	| "verifying"
	| "extracting"
	| "organizing"
	| "scanning"
	| "matching_metadata"
	| "importing_game";

export interface InstallRequest {
	v: number;
	provider: string;
	resource_id: string;
	url: string;
	file_name: string;
	archive_format: string;
	archive_password?: string | null;
	size: number;
	checksum_algo?: "sha256" | "blake3" | null;
	checksum?: string | null;
	expires_at?: number | null;
	bgm_id?: string | null;
	vndb_id?: string | null;
	hikarinagi_id?: string | null;
	title: string;
}

export interface GameInstallResultV2 {
	version: 2;
	game_id?: GameId | null;
	install_path: string;
	executable?: string | null;
	created_new_game?: boolean | null;
	matched_by?: "bgm" | "vndb" | "hikarinagi" | null;
}

export interface GameInstallPayloadV1 extends InstallRequest {
	install_root: string;
}

export interface Task {
	id: TaskId;
	task_type: string;
	title: string;
	status: TaskStatus;
	stage?: string | null;
	payload_json: unknown;
	result_json?: unknown | null;
	progress_current: number;
	progress_total?: number | null;
	progress_unit?: string | null;
	bytes_per_second?: number | null;
	received_bytes?: number | null;
	displayed_progress?: number;
	recovery_target?: number;
	dedupe_key?: string | null;
	error_code?: string | null;
	error_message?: string | null;
	created_at: number;
	started_at?: number | null;
	updated_at: number;
	finished_at?: number | null;
}

export interface GameInstallTask extends Task {
	task_type: "game_install";
	stage?: GameInstallStage | null;
	payload_json: GameInstallPayloadV1;
	result_json?: GameInstallResultV2 | null;
}

export function isGameInstallTask(task: Task): task is GameInstallTask {
	if (task.task_type !== "game_install") return false;
	const payload = task.payload_json;
	// 旧任务的未知载荷仍可显示错误和删除，但不能进入自动匹配或重试流程。
	if (
		!payload ||
		typeof payload !== "object" ||
		!("v" in payload) ||
		payload.v !== 1
	)
		return false;
	const fields = payload as Record<string, unknown>;
	if (
		![
			"provider",
			"resource_id",
			"url",
			"file_name",
			"archive_format",
			"title",
			"install_root",
		].every((key) => typeof fields[key] === "string") ||
		typeof fields.size !== "number"
	)
		return false;
	const result = task.result_json;
	if (result == null) return true;
	if (
		typeof result !== "object" ||
		!("version" in result) ||
		result.version !== 2
	)
		return false;
	return (
		"install_path" in result &&
		typeof result.install_path === "string" &&
		(!("game_id" in result) ||
			result.game_id == null ||
			parseEntityId(result.game_id) !== null)
	);
}

export interface InstallRequestRejection {
	code: string;
	message: string;
}

export interface TaskProgressEvent {
	task_id: TaskId;
	status: TaskStatus;
	stage?: string | null;
	progress_current: number;
	progress_total?: number | null;
	progress_unit?: string | null;
	bytes_per_second?: number | null;
	received_bytes?: number | null;
}

export interface GameInstallMetadataRequestedEvent {
	task_id: TaskId;
}

export interface InstallCompletedEvent {
	task_id: TaskId;
	game_id: GameId;
	result_path: string;
	executable?: string | null;
	executable_missing: boolean;
	used_actual_path: boolean;
}

export interface InstallFailedEvent {
	task_id: TaskId;
	game_id?: GameId | null;
	error_code: string;
	error_message: string;
}

class TaskService extends BaseService {
	takePendingRequests(): Promise<InstallRequest[]> {
		return this.invoke<InstallRequest[]>("take_pending_install_requests");
	}

	takePendingRejections(): Promise<InstallRequestRejection[]> {
		return this.invoke<InstallRequestRejection[]>(
			"take_pending_install_rejections",
		);
	}

	createGameInstallTask(
		request: InstallRequest,
		installRoot: string,
	): Promise<GameInstallTask> {
		return this.invoke<GameInstallTask>("create_game_install_task", {
			request,
			installRoot,
		});
	}

	listTasks(): Promise<Task[]> {
		return this.invoke<Task[]>("list_tasks");
	}

	retryTask(
		taskId: TaskId,
		payload?: InstallRequest,
		archivePassword?: string,
	): Promise<Task> {
		return this.invoke<Task>("retry_task", {
			taskId,
			payload: payload ?? null,
			archivePassword: archivePassword ?? null,
		});
	}

	pauseTask(taskId: TaskId): Promise<Task> {
		return this.invoke<Task>("pause_task", { taskId });
	}

	resumeTask(taskId: TaskId): Promise<Task> {
		return this.invoke<Task>("resume_task", { taskId });
	}

	cancelTask(taskId: TaskId): Promise<Task> {
		return this.invoke<Task>("cancel_task", { taskId });
	}

	deleteTask(taskId: TaskId): Promise<void> {
		return this.invoke<void>("delete_task", { taskId });
	}

	completeGameInstall(
		taskId: TaskId,
		metadata: InsertGameParams,
	): Promise<Task> {
		return this.invoke<Task>("complete_game_install_task", {
			taskId,
			metadata,
		});
	}

	failGameInstallMetadata(taskId: TaskId, errorMessage: string): Promise<Task> {
		return this.invoke<Task>("fail_game_install_metadata", {
			taskId,
			errorMessage,
		});
	}
}

export const taskService = new TaskService();
