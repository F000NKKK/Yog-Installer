//! The desktop host imports this type across the crate boundary.
use std::collections::BTreeMap;
use yog_installer_core::version_choices::VersionChoices;

#[test]
fn version_choices_are_public_and_serializable_for_the_desktop_host() {
    let choices = BTreeMap::from([("example", VersionChoices::default())]);
    let json = serde_json::to_value(choices).unwrap();
    assert_eq!(json["example"]["offered"], serde_json::json!([]));
    assert_eq!(json["example"]["compatible"], serde_json::json!([]));
}
