//! Embute o manifesto UTF-8 no executável do Windows (`activeCodePage=UTF-8`, Windows 10 1903+),
//! para bibliotecas C/C++ carregadas dinamicamente (como o `sherpa-onnx`) abrirem caminhos com
//! acento usando UTF-8 sem abortar o processo.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=leme.manifest");

    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if os == "windows" && env == "msvc" {
        let dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR ausente");
        let manifest = std::path::Path::new(&dir).join("leme.manifest");
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
            manifest.display()
        );
    }
}
