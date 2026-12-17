// Shared by the build scripts. Gives a file the product details that Windows shows in its
// properties. A signed file has to have them.

fn describe(what: &str) {
    if std::env::var("CARGO_CFG_WINDOWS").is_err() {
        return;
    }
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../product.rs");
    tauri_winres::WindowsResource::new()
        .set("ProductName", "Yelloud")
        .set("FileDescription", what)
        .set("CompanyName", env!("CARGO_PKG_AUTHORS"))
        .set("LegalCopyright", "\u{a9} 2026 Mohamed Fayis Elayodath. GPL-3.0-or-later.")
        .compile()
        .expect("the product details could not be added");
}
