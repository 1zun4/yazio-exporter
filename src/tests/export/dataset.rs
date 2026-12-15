use super::*;

#[test]
fn everything_is_on_by_default() {
    let (selected, forced) = resolve(&[], &[]);
    assert_eq!(selected.len(), ALL.len());
    assert!(forced.is_empty());
}

#[test]
fn include_replaces_the_default_set() {
    let (selected, _) = resolve(&[Weight], &[]);
    assert_eq!(selected, [Weight].into_iter().collect());
}

#[test]
fn exclude_subtracts_from_the_default_set() {
    let (selected, _) = resolve(&[], &[Feelings, Goals]);
    assert!(!selected.contains(&Feelings));
    assert!(!selected.contains(&Goals));
    assert!(selected.contains(&Diary));
}

#[test]
fn dependencies_are_pulled_back_in_and_reported() {
    // products are meaningless without the diary entries that reference them
    let (selected, forced) = resolve(&[Products], &[]);
    assert!(selected.contains(&Diary));
    assert!(forced.is_empty());

    let (selected, forced) = resolve(&[], &[Diary]);
    assert!(selected.contains(&Diary), "re-added by Products/Recipes");
    assert_eq!(forced, [Diary]);
}
