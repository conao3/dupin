{ inputs, ... }:
let
  treefmt =
    { lib, pkgs, ... }:
    {
      projectRootFile = "flake.nix";

      programs = {
        deadnix.enable = true;
        nixfmt.enable = true;
        statix.enable = true;
        rustfmt = {
          enable = true;
          package = import ./rust-toolchain.nix { rust-bin = inputs.rust-overlay.lib.mkRustBin { } pkgs; };
          edition = "2024";
        };
        typos = {
          enable = true;
          configFile = "./typos.toml";
          autoFix = false;
        };
      };

      settings.global.excludes = [
        "assets/**"
        ".github/tagpr-template.md"
        "Cargo.lock"
        "flake.lock"
        "VERSION"
        "*.png"
        "telemetry/src/v1/ping-schema.gen.ts"
        "examples/extensions/*/dist/**"
      ];

      settings.formatter = {
        deadnix.priority = 1;
        statix.priority = 2;
        nixfmt.priority = 3;
        oxfmt = {
          command = lib.getExe pkgs.oxfmt;
          options = [ "--no-error-on-unmatched-pattern" ];
          includes = [ "*" ];
          priority = 4;
        };
        actionlint = {
          command = lib.getExe pkgs.actionlint;
          includes = [
            ".github/workflows/*.yaml"
            ".github/workflows/*.yml"
          ];
          priority = 5;
        };
        zizmor = {
          command = lib.getExe pkgs.zizmor;
          options = [
            "--offline"
            "--min-severity"
            "high"
            "--min-confidence"
            "high"
          ];
          includes = [
            ".github/workflows/*.yaml"
            ".github/workflows/*.yml"
          ];
          priority = 6;
        };
        nufmt = {
          command = lib.getExe pkgs.nufmt;
          includes = [ "*.nu" ];
          priority = 7;
        };
        rustfmt.priority = 8;
        comments = {
          command = lib.getExe (
            pkgs.writeShellApplication {
              name = "dupin-comment-lint";
              runtimeInputs = [
                pkgs.ast-grep
                pkgs.gnugrep
              ];
              text = ''
                if grep -n 'ast-grep[-]ignore' "$@"; then
                  echo 'Comments cannot be suppressed.' >&2
                  exit 1
                fi
                ast-grep scan --config ${
                  import ./comment-lint.nix { inherit lib pkgs; }
                } --custom-languages allow --report-style short "$@"
              '';
            }
          );
          includes = [
            "*.bash"
            "*.css"
            "*.html"
            "*.js"
            "*.mjs"
            "*.nix"
            "*.nu"
            "*.py"
            "*.rb"
            "*.rs"
            "*.sh"
            "*.svelte"
            "*.swift"
            "*.toml"
            "*.ts"
            "*.tsx"
            "*.wgsl"
            "*.yaml"
            "*.yml"
            "justfile"
          ];
          excludes = [
            "*/dupin.d.ts"
            "crates/dupin-ext-sdk/templates/**"
            "examples/extensions/*/rolldown.config.ts"
          ];
          priority = 9;
        };
      };
    };
in
{
  perSystem.treefmt = treefmt;

  flake.formatter.x86_64-linux = inputs.treefmt-nix.lib.mkWrapper inputs.nixpkgs.legacyPackages.x86_64-linux treefmt;
}
