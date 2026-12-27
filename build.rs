fn main() {
    println!("cargo:rerun-if-changed=assets/windows.rc");
    println!("cargo:rerun-if-changed=assets/Multi-Launcher.ico");
    embed_resource::compile(
        "assets/windows.rc",
        embed_resource::ParamsIncludeDirs(["assets"]),
    )
    .manifest_required()
    .expect("could not embed the Windows application icon");
}
