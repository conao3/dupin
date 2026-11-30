{ inputs, ... }:
{
  # The autofix.ci workflow relocks Cargo.lock on a Linux runner.
  flake.packages.x86_64-linux.rust-toolchain = import ./rust-toolchain.nix {
    rust-bin = inputs.rust-overlay.lib.mkRustBin { } inputs.nixpkgs.legacyPackages.x86_64-linux;
  };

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
        inherit (config.packages) cargo-hawk;
      };
      blacksmith = pkgs.callPackage ./blacksmith.nix { };
      # scripts/package-app.nu lays out Dupin.dmg over this.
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
          dmg-background
          blacksmith
          changelogithub
          rolldown
          ;
        rust-toolchain = rustToolchain;
        dupin-latency = dupin.latencyBinary;
        dupin-search-quality = dupin.searchQualityBinary;
        # What scripts/package-app.nu signs: the one build that can send the usage ping.
        dupin-release = dupin.release;
        default = dupin;
      };
    };
}
