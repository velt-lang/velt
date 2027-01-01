fn main() {
    println!("cargo:rerun-if-changed=bound.c");
    cc::Build::new().file("bound.c").compile("bound_c");
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    // The system's own header, which bindgen finds only in the right SDK.
    bindgen::Builder::default()
        .header("bound.h")
        .allowlist_type("timeval")
        .allowlist_function("bound_.*")
        .generate()
        .unwrap()
        .write_to_file(out.join("bindings.rs"))
        .unwrap();
}
