use crate::Record;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Debug, Serialize, Deserialize)]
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
    let tags = retained(origins, refs, |source| {
        records
            .iter()
            .find(|r| &r.source == source && !r.data.is_null())
            .map(|r| r.external_id.as_str())
    });
    if let Some(record) = records
        .iter_mut()
        .find(|r| &r.source == kun && r.data.is_object())
    {
        record.data["tags"] = serde_json::json!(tags);
    }
}

pub fn retained<'a, 'b, S: PartialEq>(
    origins: &'a [TagOrigin<S>],
    refs: &[Record<S>],
    adopted: impl Fn(&S) -> Option<&'b str>,
) -> Vec<&'a str> {
    let mut seen = HashSet::new();
    origins
        .iter()
        .filter(|tag| {
            let Some(source) = &tag.source else {
                return true;
            };
            let Some(id) = adopted(source) else {
                return true;
            };
            refs.iter()
                .any(|r| &r.source == source && r.external_id != id)
        })
        .map(|tag| tag.name.trim())
        .filter(|name| !name.is_empty() && seen.insert(*name))
        .collect()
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
