{
  pkgs ? import <nixpkgs> { },
}:
let
  locked = builtins.mapAttrs (
    _: node:
    builtins.fetchTarball {
      url = "https://github.com/${node.locked.owner}/${node.locked.repo}/archive/${node.locked.rev}.tar.gz";
      sha256 = node.locked.narHash;
    }
  ) { inherit ((builtins.fromJSON (builtins.readFile ./flake.lock)).nodes) crane rust-overlay; };
  rustToolchain = import ./nix/rust-toolchain.nix {
    inherit (pkgs.extend (import locked.rust-overlay)) rust-bin;
  };
  craneLib = (import locked.crane { inherit pkgs; }).overrideToolchain rustToolchain;
in
pkgs.callPackage ./package.nix {
  rustPlatform = pkgs.makeRustPlatform {
    cargo = rustToolchain;
    rustc = rustToolchain;
  };
  cargoVendorDir = import ./nix/cargo-vendor.nix { inherit craneLib; };
}
