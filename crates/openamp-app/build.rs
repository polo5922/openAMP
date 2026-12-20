fn main() {
    println!("cargo:rerun-if-changed=openamp.rc");
    println!("cargo:rerun-if-changed=../../assets/openamp.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("openamp.rc", embed_resource::NONE).manifest_optional().unwrap();
    }
}
