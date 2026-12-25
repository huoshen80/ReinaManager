pub use reinacli::identity::*;

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn accepts_only_complete_business_identity() {
        let id = Uuid::now_v7();
        assert_eq!(parse(&id.to_string().to_uppercase()).unwrap(), id);
        for invalid in [
            "42",
            "",
            "00000000-0000-0000-0000-000000000000",
            "550e8400-e29b-41d4-a716-446655440000",
            "019a0000-0000-7000-0000-000000000001",
        ] {
            assert!(parse(invalid).is_err(), "{invalid}");
        }
        assert!(parse(&id.simple().to_string()).is_err());
        assert!(serde_json::from_str::<EntityId>("42").is_err());
        assert!(serde_json::from_str::<EntityId>(&format!("\"{}\"", id.simple())).is_err());
        assert_eq!(
            serde_json::from_str::<EntityId>(&format!("\"{id}\""))
                .unwrap()
                .0,
            id
        );
    }
}
