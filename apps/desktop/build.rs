//! Puts Info.plist into the program itself, because the app is a bare program and no bundle. macOS ends a program that
//! asks for the camera without saying what for.

use std::env;
use std::path::Path;

fn main() {
    println!("cargo::rerun-if-changed=Info.plist");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let folder = env::var("CARGO_MANIFEST_DIR").expect("cargo says where the crate is");
        let list = Path::new(&folder).join("Info.plist");
        println!(
            "cargo::rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__info_plist,{}",
            list.display()
        );
    }
}
