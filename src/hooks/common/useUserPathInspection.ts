import { useCallback, useEffect, useRef, useState } from "react";
import { fileService } from "@/services/invoke";
import type { UserPathInspection } from "@/services/invoke/fileService";

export interface UserPathInspectionState {
	inspection: UserPathInspection | null;
	error: unknown;
	isLoading: boolean;
	inspectedValue: string;
}

export interface UserPathInspectionControls extends UserPathInspectionState {
	inspect: (value?: string) => Promise<void>;
	markEditing: (value: string) => void;
}

const EMPTY_STATE: UserPathInspectionState = {
	inspection: null,
	error: null,
	isLoading: false,
	inspectedValue: "",
};

/** 对用户配置路径做轻量预览，不把输入过程写入全局查询缓存。 */
export function useUserPathInspection(
	value: string,
	enabled = true,
	gameDir?: string | null,
): UserPathInspectionControls {
	const requestIdRef = useRef(0);
	const previousKeyRef = useRef<string>();
	const expectedEditedValueRef = useRef<string | null>(null);
	const inFlightRequestRef = useRef<{
		key: string;
		promise: Promise<void>;
	} | null>(null);
	const [state, setState] = useState<UserPathInspectionState>(EMPTY_STATE);

	const inspect = useCallback(
		async (requestedValue = value) => {
			const inspectedValue = requestedValue.trim();
			if (!enabled || !inspectedValue) {
				++requestIdRef.current;
				inFlightRequestRef.current = null;
				setState(EMPTY_STATE);
				return;
			}

			const requestKey = `${gameDir ?? ""}\0${inspectedValue}`;
			const inFlightRequest = inFlightRequestRef.current;
			if (inFlightRequest?.key === requestKey) {
				await inFlightRequest.promise;
				return;
			}

			const requestId = ++requestIdRef.current;
			setState({
				inspection: null,
				error: null,
				isLoading: true,
				inspectedValue,
			});
			const promise = (async () => {
				try {
					const inspection = await fileService.inspectUserPath(
						inspectedValue,
						gameDir,
					);
					if (requestId === requestIdRef.current) {
						setState({
							inspection,
							error: null,
							isLoading: false,
							inspectedValue,
						});
					}
				} catch (error: unknown) {
					if (requestId === requestIdRef.current) {
						setState({
							inspection: null,
							error,
							isLoading: false,
							inspectedValue,
						});
					}
				}
			})();
			inFlightRequestRef.current = { key: requestKey, promise };
			await promise;
			if (inFlightRequestRef.current?.promise === promise) {
				inFlightRequestRef.current = null;
			}
		},
		[enabled, gameDir, value],
	);

	const markEditing = useCallback((nextValue: string) => {
		expectedEditedValueRef.current = nextValue.trim();
		++requestIdRef.current;
		inFlightRequestRef.current = null;
		setState({
			...EMPTY_STATE,
			inspectedValue: nextValue.trim(),
		});
	}, []);

	useEffect(() => {
		const nextValue = value.trim();
		const nextKey = `${gameDir ?? ""}\0${nextValue}`;
		const previousKey = previousKeyRef.current;
		previousKeyRef.current = nextKey;

		if (!enabled || !nextValue) {
			expectedEditedValueRef.current = null;
			++requestIdRef.current;
			setState(EMPTY_STATE);
			return;
		}

		if (expectedEditedValueRef.current === nextValue) {
			expectedEditedValueRef.current = null;
			return;
		}
		if (previousKey === nextKey && previousKey !== undefined) return;
		expectedEditedValueRef.current = null;
		void inspect(nextValue);
	}, [enabled, gameDir, inspect, value]);

	return { ...state, inspect, markEditing };
}
