//! The command `autosynth` under the name of the package, see `Cargo.toml`.

#[path = "autosynth/main.rs"]
mod autosynth;

fn main() -> std::process::ExitCode {
    autosynth::main()
}
