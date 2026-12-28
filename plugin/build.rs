use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=editor/mac.m");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let object = out.join("mac.o");
    assert!(
        Command::new("xcrun")
            .args([
                "clang",
                "-arch",
                "arm64",
                "-mmacosx-version-min=11.0",
                "-fobjc-arc",
                "-fvisibility=hidden",
                "-Wall",
                "-Werror",
                "-c",
                "editor/mac.m",
                "-o"
            ])
            .arg(&object)
            .status()
            .unwrap()
            .success()
    );
    assert!(
        Command::new("xcrun")
            .args(["ar", "rcs"])
            .arg(out.join("libeditor.a"))
            .arg(object)
            .status()
            .unwrap()
            .success()
    );
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=editor");
    println!("cargo:rustc-link-lib=framework=WebKit");
    println!("cargo:rustc-link-lib=framework=AppKit");
    println!("cargo:rustc-link-lib=objc");
}
