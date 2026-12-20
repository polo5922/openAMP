fn main() {
    println!("cargo:rerun-if-changed=openhamp.rc");
    println!("cargo:rerun-if-changed=../../assets/openhamp.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("openhamp.rc", embed_resource::NONE).manifest_optional().unwrap();
    }
}
