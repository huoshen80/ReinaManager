use crate::Record;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Serialize, Deserialize)]
pub struct TagOrigin<S> {
    pub source: Option<S>,
    pub name: String,
}

/// 仅移除实际采用的同一作品已有的转译标签，未知来源和身份冲突的标签保留。
pub fn clean<S: PartialEq>(
    records: &mut [Record<S>],
    kun: &S,
    origins: &[TagOrigin<S>],
    refs: &[Record<S>],
) {
    if origins.is_empty() {
        return;
    }
    let mut seen = HashSet::new();
    let tags = origins
        .iter()
        .filter(|tag| {
            !records.iter().any(|record| {
                !record.data.is_null()
                    && tag.source.as_ref() == Some(&record.source)
                    && !refs
                        .iter()
                        .any(|r| r.source == record.source && r.external_id != record.external_id)
            })
        })
        .map(|tag| tag.name.trim())
        .filter(|name| !name.is_empty() && seen.insert(*name))
        .collect::<Vec<_>>();
    if let Some(record) = records
        .iter_mut()
        .find(|r| &r.source == kun && r.data.is_object())
    {
        record.data["tags"] = serde_json::json!(tags);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn translations_survive_until_the_referenced_edition_is_adopted() {
        let mut records = [
            Record {
                source: "kun",
                external_id: "1".into(),
                data: json!({}),
            },
            Record {
                source: "vndb",
                external_id: "v2".into(),
                data: json!({}),
            },
        ];
        let origins = [
            TagOrigin {
                source: Some("vndb"),
                name: "译名".into(),
            },
            TagOrigin {
                source: None,
                name: "原创".into(),
            },
        ];
        let refs = [Record {
            source: "vndb",
            external_id: "v1".into(),
            data: json!(null),
        }];
        clean(&mut records, &"kun", &origins, &refs);
        assert_eq!(records[0].data["tags"], json!(["译名", "原创"]));
        records[1].external_id = "v1".into();
        clean(&mut records, &"kun", &origins, &refs);
        assert_eq!(records[0].data["tags"], json!(["原创"]));
    }
}
