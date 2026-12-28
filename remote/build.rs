use std::env;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("TARGET").unwrap() == "wasm32-unknown-unknown" {
        let flags = env::var("CARGO_ENCODED_RUSTFLAGS").unwrap_or_default();
        assert!(
            flags
                .split('\x1f')
                .any(|f| f == "link-arg=--max-memory=79691776"),
            "the Worker requires the 76 MiB Wasm ceiling; use remote/build.sh"
        );
    }
}
