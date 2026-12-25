/**
 * @file useVirtualCollections Hook
 * @description 虚拟分组生成器，开发商分组复用 GameIndex 中的预构建索引
 * @module src/hooks/features/collections/useVirtualCollections
 */

import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import type { Category } from "@/types/collection";
import { type GameIndex, UNKNOWN_DEVELOPER_KEY } from "@/utils/game/gameIndex";

/**
 * 判断是否为虚拟分类
 */
export function isVirtualCategory(category: Category): boolean {
	return category.type === "developer";
}

function translateDeveloperCategoryName(
	name: string,
	unknownDeveloper: string,
): string {
	return name === UNKNOWN_DEVELOPER_KEY ? unknownDeveloper : name;
}

/**
 * 生成开发商分类列表
 *
 * 分类计数和排序来自 GameIndex，Hook 只负责把内部未知开发商 key 映射为当前语言文案。
 */
export function useDeveloperCategories(
	gameIndex: Pick<GameIndex, "developerCategories">,
): Category[] {
	const { t } = useTranslation();
	const unknownDeveloper = t("category.unknownDeveloper", "未知开发商");

	return useMemo(
		() =>
			gameIndex.developerCategories.map((category) => ({
				...category,
				virtualKey: category.name,
				name: translateDeveloperCategoryName(category.name, unknownDeveloper),
			})),
		[gameIndex.developerCategories, unknownDeveloper],
	);
}

/**
 * 统一的虚拟分类 Hook
 * 返回所有虚拟分类相关的数据和方法
 */
export function useVirtualCategories(
	gameIndex: Pick<GameIndex, "developerCategories" | "developerGameIdsByName">,
) {
	const developerCategories = useDeveloperCategories(gameIndex);
	const { t } = useTranslation();
	const unknownDeveloper = t("category.unknownDeveloper", "未知开发商");

	/**
	 * 获取虚拟分类的名称（用于面包屑）
	 */
	const getVirtualCategoryName = (
		categoryKey: string | null,
	): string | null => {
		return categoryKey
			? translateDeveloperCategoryName(categoryKey, unknownDeveloper)
			: null;
	};

	return {
		developerCategories,
		getVirtualCategoryName,
	};
}
