fn main() {
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=packaging/windows/marklight.ico");
    println!("cargo:rerun-if-changed=packaging/windows/marklight.exe.manifest");

    #[cfg(windows)]
    {
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
            let mut res = winresource::WindowsResource::new();
            res.set_icon("packaging/windows/marklight.ico")
                .set_manifest_file("packaging/windows/marklight.exe.manifest")
                .set("ProductName", "Marklight")
                .set("FileDescription", "Marklight Markdown Notepad")
                .set("CompanyName", "Marklight")
                .set("LegalCopyright", "Copyright (c) Marklight Contributors")
                .set("OriginalFilename", "marklight.exe")
                .set("InternalName", "marklight");
            res.compile()
                .expect("failed to compile Windows resources");
        }
    }
}
