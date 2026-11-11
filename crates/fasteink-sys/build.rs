// Compiles the vendored core as it is (third_party/fasteink/VENDORED.md): no local changes.
fn main() {
    let core = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../third_party/fasteink/core");
    let mut build = cc::Build::new();
    build.include(core.join("include")).flag("-std=c11").warnings(true).opt_level(2);
    for file in ["fasteink.c", "ebc_driver.c", "rotate.c"] {
        let path = core.join("src").join(file);
        println!("cargo:rerun-if-changed={}", path.display());
        build.file(path);
    }
    println!("cargo:rerun-if-changed={}", core.join("include/fasteink.h").display());
    build.compile("fasteink");
}
