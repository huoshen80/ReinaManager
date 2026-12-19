use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record<S> {
    pub source: S,
    pub external_id: String,
    pub data: Value,
}

/// 详情中的显式 null 也要保留，仅从搜索候选补齐缺失字段。
pub fn merge_detail<S: PartialEq>(candidate_data: Value, detail: &mut Record<S>, kun: &S) {
    // Kun 搜索摘要与详情结构不同，不能补回详情已过滤的字段。
    if &detail.source == kun {
        return;
    }
    if let (Value::Object(base), Value::Object(detail)) = (candidate_data, &mut detail.data) {
        for (key, value) in base {
            detail.entry(key).or_insert(value);
        }
    }
}

/// 后传入的完整资料优先。只有关联身份且 ID 冲突时，不能任意保留其一。
pub fn merge_sources<S: PartialEq>(
    records: impl IntoIterator<Item = Record<S>>,
    order: &[S],
) -> Vec<Record<S>> {
    let mut slots: Vec<(Option<Record<S>>, bool)> = order.iter().map(|_| (None, false)).collect();
    for record in records {
        let Some(index) = order.iter().position(|source| *source == record.source) else {
            continue;
        };
        let (slot, conflicted) = &mut slots[index];
        if !record.data.is_null() {
            *slot = Some(record);
        } else if let Some(previous) = slot {
            if previous.data.is_null() && previous.external_id != record.external_id {
                *conflicted = true;
                *slot = None;
            }
        } else if !*conflicted {
            *slot = Some(record);
        }
    }
    slots.into_iter().filter_map(|(record, _)| record).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn conflicting_references_stay_unresolved_until_a_full_record_is_selected() {
        let link = |id: &str| Record {
            source: "bgm",
            external_id: id.into(),
            data: Value::Null,
        };
        let links = [link("1"), link("2"), link("1")];
        assert!(merge_sources(links.clone(), &["bgm"]).is_empty());
        let full = Record {
            data: json!({"name":"作品"}),
            ..link("3")
        };
        for records in [
            vec![full.clone(), link("2"), link("1")],
            vec![link("2"), link("1"), full],
        ] {
            let result = merge_sources(records, &["bgm"]);
            assert_eq!(result.len(), 1);
            assert_eq!(result[0].external_id, "3");
        }
    }
}
