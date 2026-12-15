use super::*;

#[test]
fn weight_splits_the_timestamp_into_a_joinable_date() {
    let table = weight(&[BodyValue {
        date: "2026-08-02 20:14:37".into(),
        value: 81.5,
    }]);
    assert_eq!(table.rows[0][0], Cell::Str("2026-08-02".into()));
    assert_eq!(table.rows[0][1], Cell::Str("2026-08-02 20:14:37".into()));
    assert_eq!(table.rows[0][2], Cell::Num(81.5));
}

#[test]
fn redacting_the_profile_blanks_identity_but_keeps_the_body_data() {
    let user = User {
        registration_date: "2022-09-19 10:00:00".into(),
        email: Some("someone@example.com".into()),
        uuid: Some("abc".into()),
        body_height: Some(180.0),
        sex: Some("male".into()),
        ..User::default()
    };
    let table = profile(&user, true);
    let at = |name: &str| table.columns.iter().position(|c| c == name).unwrap();
    assert_eq!(table.rows[0][at("email")], Cell::Null);
    assert_eq!(table.rows[0][at("uuid")], Cell::Null);
    assert_eq!(table.rows[0][at("body_height_cm")], Cell::Int(180));
    assert_eq!(table.rows[0][at("sex")], Cell::Str("male".into()));
}
