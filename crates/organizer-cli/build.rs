fn main() {
    // longPathAware manifest must be embedded in the final binary crate;
    // link args from a library build script do not propagate to dependents.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_manifest::embed_manifest(
            embed_manifest::new_manifest("organizer")
                .long_path_aware(embed_manifest::manifest::Setting::Enabled),
        )
        .expect("failed to embed Windows longPathAware manifest");
    }
}
