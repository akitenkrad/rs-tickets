use rs_tickets::jira::{FieldOverrides, JiraCredentials, select_fields};

#[test]
fn custom_fields_are_detected_from_real_v3_field_shapes_and_can_be_overridden() {
    let fields: serde_json::Value = serde_json::from_str(include_str!("../fixtures/jira/fields.json")).unwrap();
    let selected = select_fields(&fields, &FieldOverrides::default()).unwrap();
    assert_eq!(selected.start, "customfield_10015");
    assert_eq!(selected.points, "customfield_10016");
    assert_eq!(selected.sprint, "customfield_10020");
    let selected = select_fields(
        &fields,
        &FieldOverrides {
            start: Some("customfield_1".to_owned()),
            points: Some("customfield_2".to_owned()),
            sprint: Some("customfield_3".to_owned()),
        },
    )
    .unwrap();
    assert_eq!(
        (selected.start.as_str(), selected.points.as_str(), selected.sprint.as_str()),
        ("customfield_1", "customfield_2", "customfield_3")
    );
}

#[test]
fn ambiguous_or_missing_custom_fields_are_invalid_and_list_candidates() {
    let mut fields: serde_json::Value = serde_json::from_str(include_str!("../fixtures/jira/fields.json")).unwrap();
    fields
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"id":"customfield_99999","name":"Start date","schema":{"custom":"other"}}));
    let error = select_fields(&fields, &FieldOverrides::default()).unwrap_err().to_string();
    assert!(error.contains("customfield_10015"));
    assert!(error.contains("customfield_99999"));
}

#[test]
fn environment_credentials_take_precedence_and_debug_always_redacts_secrets() {
    let credentials = JiraCredentials::load_with(Some("demo@example.invalid".to_owned()), Some("secret-token".to_owned()), || {
        panic!("keychain must not be called when both environment values exist")
    })
    .unwrap();
    let debug = format!("{credentials:?}");
    assert!(!debug.contains("secret-token"));
    assert!(!debug.contains("demo@example.invalid"));
    assert!(debug.contains("REDACTED"));
}
