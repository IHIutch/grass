fn main() {
    napi_build::setup();
    // Or else the linker writes down where it puts the file.
    if std::env::var("CARGO_CFG_TARGET_VENDOR").is_ok_and(|vendor| vendor == "apple") {
        println!("cargo:rustc-cdylib-link-arg=-Wl,-install_name,engine.node");
    }
}
