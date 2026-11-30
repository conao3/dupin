# rust-toolchain.toml's toolchain, for every Rust derivation, the development shell and rustfmt.
{ rust-bin }:
rust-bin.fromRustupToolchainFile ../rust-toolchain.toml
