//! Embeds the app icon into the Windows executable. Does nothing when
//! building for other targets.

fn main() {
    println!("cargo:rerun-if-changed=assets/icon/app.rc");
    println!("cargo:rerun-if-changed=assets/icon/icon.ico");
    // Required: a release without its icon should fail the build, not ship.
    embed_resource::compile("assets/icon/app.rc", embed_resource::NONE)
        .manifest_required()
        .unwrap();
}
