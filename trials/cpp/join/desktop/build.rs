// Builds rocketfactory's C++ library as a static library and links it, with the C++ runtime it needs.
use std::path::PathBuf;

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let sources = ["pool", "composite", "blur", "colour", "path", "capi"].map(|f| root.join(format!("src/{f}.cpp")));
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++20")
        .opt_level(3)
        .include(root.join("include"))
        .include(root.join("src"))
        .flag("-ffp-contract=fast")
        .flag_if_supported("-Wno-psabi")
        .files(&sources);
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86_64") {
        build.flag("-march=x86-64-v3");
    }
    build.compile("rocketfactory"); // also links the C++ standard library (libstdc++ here)
    for s in &sources {
        println!("cargo:rerun-if-changed={}", s.display());
    }
    println!("cargo:rerun-if-changed={}", root.join("src").display());
    println!("cargo:rerun-if-changed={}", root.join("include/rocketfactory/rf.h").display());
}
