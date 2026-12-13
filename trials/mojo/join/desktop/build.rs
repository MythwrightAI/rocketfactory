//! Links librocket.so, which `MODE=lib trials/mojo/build` makes in trials/mojo/build-lib/.
//! The program finds it, and the Mojo runtime libraries it needs, by an rpath: here the folder it was built in,
//! and `$ORIGIN` for a copy shipped with the libraries beside it.
use std::path::PathBuf;

fn main() {
    let lib = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../build-lib").canonicalize()
        .expect("no trials/mojo/build-lib: build it first with MODE=lib trials/mojo/build");
    println!("cargo:rerun-if-changed={}", lib.join("librocket.so").display());
    println!("cargo:rustc-link-search=native={}", lib.display());
    println!("cargo:rustc-link-lib=dylib=rocket");
    println!("cargo:rustc-link-arg=-Wl,-rpath,$ORIGIN:{}", lib.display());
}
