fn main() {
    println!("cargo:rerun-if-changed=assets/stubup.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/stubup.ico")
            .set("ProductName", "StubUp")
            .set("FileDescription", "StubUp PDF takeoff")
            .compile()
            .expect("compile StubUp Windows icon resource");
    }
}
