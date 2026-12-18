include!("../product.rs");

fn main() {
    describe("Yelloud Helper");
    // Restrict implicit DLL loads to System32 so the elevated helper cannot be hijacked via CWD/PATH.
    println!("cargo:rustc-link-arg=/DEPENDENTLOADFLAG:0x800");
}
