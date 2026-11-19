use organizer_core::catalog::Catalog;

#[test]
fn builtin_catalog_covers_requested_types() {
    let c = Catalog::builtin();
    c.validate().unwrap();
    for ext in [
        "apk", "torrent", "srt", "iso", "epub", "blend", "woff2", "sqlite", "eml", "vcf",
    ] {
        assert!(c.lookup(ext).is_some(), "missing extension {ext}");
    }
    assert!(c.categories.len() >= 20, "categories: {}", c.categories.len());
    assert!(
        c.extensions().count() >= 250,
        "extensions: {}",
        c.extensions().count()
    );
}

#[test]
fn lookup_is_case_insensitive_and_rejects_dots() {
    let c = Catalog::builtin();
    assert_eq!(c.lookup("APK").map(|x| x.id.as_str()), Some("apps"));
    assert!(c.lookup(".apk").is_none());
    assert!(c.lookup("").is_none());
}

#[test]
fn validate_rejects_duplicates_and_bad_extensions() {
    let mut c = Catalog::builtin().clone();
    c.categories[1].extensions.push("apk".into());
    assert!(c.validate().is_err());
    let mut c = Catalog::builtin().clone();
    c.categories[0].extensions.push(".apk".into());
    assert!(c.validate().is_err());
    let mut c = Catalog::builtin().clone();
    c.categories[0].destination = "C:\\Windows\\Apps".into();
    assert!(c.validate().is_err());
}
