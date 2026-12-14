import type { FullGameData, GameData } from "@/types";
import { getSourceIdMap } from "../sourceRecord";

const nullToUndefined = <T>(value: T | null | undefined): T | undefined =>
	value ?? undefined;

/** 展平后端展示结果，保留原始自定义字段供编辑使用。 */
export function getDisplayGameData(fullData: FullGameData): GameData {
	return {
		...fullData.display,
		cloud_covers: fullData.cloud_covers,
		custom_cover: fullData.custom_cover ?? undefined,
		id: fullData.id,
		id_type: fullData.id_type,
		sourceIds: getSourceIdMap(fullData),
		date: fullData.date,
		localpath: nullToUndefined(fullData.localpath),
		executable: nullToUndefined(fullData.executable),
		launch_type: fullData.launch_type,
		steam_launch_id: nullToUndefined(fullData.steam_launch_id),
		savepath: nullToUndefined(fullData.savepath),
		autosave: nullToUndefined(fullData.autosave),
		maxbackups: nullToUndefined(fullData.maxbackups),
		clear: nullToUndefined(fullData.clear),
		le_launch: nullToUndefined(fullData.le_launch),
		magpie: nullToUndefined(fullData.magpie),
		custom_data: nullToUndefined(fullData.custom_data),
		created_at: fullData.created_at,
		updated_at: fullData.updated_at,
	};
}
