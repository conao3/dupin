{ inputs, lib, ... }:
{
  perSystem =
    { pkgs, ... }:
    {
      packages = lib.optionalAttrs pkgs.stdenv.hostPlatform.isDarwin {
        cargo-hawk = (pkgs.extend inputs.rust-overlay.overlays.default).callPackage ./cargo-hawk.nix { };
      };
    };
}
