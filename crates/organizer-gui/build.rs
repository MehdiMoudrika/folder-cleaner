fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_manifest::embed_manifest(
            embed_manifest::new_manifest("organizer-gui")
                .long_path_aware(embed_manifest::manifest::Setting::Enabled),
        )
        .expect("failed to embed Windows longPathAware manifest");
    }
}
