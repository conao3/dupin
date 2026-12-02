{ inputs, lib, ... }:
{
  perSystem =
    {
      config,
      pkgs,
      rustToolchain,
      ...
    }:
    let
      native = pkgs.callPackage ../package.nix {
        rustPlatform = pkgs.makeRustPlatform {
          cargo = rustToolchain;
          rustc = rustToolchain;
        };
        cargoVendorDir = import ./cargo-vendor.nix {
          craneLib = (inputs.crane.mkLib pkgs).overrideToolchain rustToolchain;
        };
      };
      rolldown = pkgs.callPackage ./rolldown.nix { };
      changelogithub = pkgs.callPackage ./changelogithub { };
      dupin = import ./cargo-artifacts.nix {
        inherit pkgs rustToolchain;
        inherit (inputs) crane;
        inherit native rolldown;
        cargo-hawk = config.packages.cargo-hawk or null;
      };
      blacksmith = pkgs.callPackage ./blacksmith.nix { };
      dmg-background =
        pkgs.runCommand "dupin-dmg-background"
          {
            nativeBuildInputs = [ pkgs.resvg ];
          }
          ''
            mkdir $out
            for scale in 1 2; do
              name=background; [ $scale = 2 ] && name=background@2x
              resvg --skip-system-fonts --use-fonts-dir ${pkgs.inter}/share/fonts \
                -w $((660 * scale)) -h $((400 * scale)) ${../packaging/dmg/background.svg} $out/$name.png
            done
          '';
    in
    {
      _module.args.rustToolchain = import ./rust-toolchain.nix {
        rust-bin = inputs.rust-overlay.lib.mkRustBin { } pkgs;
      };
      packages = {
        inherit
          dupin
          changelogithub
          rolldown
          ;
        rust-toolchain = rustToolchain;
        default = dupin;
      }
      // lib.optionalAttrs pkgs.stdenv.hostPlatform.isDarwin {
        inherit dmg-background blacksmith;
        dupin-latency = dupin.latencyBinary;
        dupin-search-quality = dupin.searchQualityBinary;
        dupin-release = dupin.release;
      };
    };
}
