{
  perSystem =
    {
      config,
      pkgs,
      rustToolchain,
      ...
    }:
    {
      devShells.default = pkgs.mkShell {
        inputsFrom = [ config.packages.dupin.baseline ];
        packages =
          with pkgs;
          [
            # rust-analyzer reads the standard library's source from the same toolchain.
            (rustToolchain.override (old: {
              extensions = old.extensions ++ [
                "rust-src"
                "rust-analyzer"
              ];
            }))
            nushell
            nodejs
            # `dupin ext build` falls back to the Rolldown on PATH for a package without its own.
            config.packages.rolldown
            # Type-checks extensions/ as `checks.extensions-typecheck` does.
            typescript
            config.packages.pnpm
            config.packages.blacksmith
            just
            config.packages.cargo-hawk
            nufmt
            config.treefmt.build.wrapper
            typos
            oxfmt
            actionlint
            zizmor
            gitleaks
            # Compresses the documentation images scripts/docs-images.nu renders.
            oxipng
            # Caption and encode the documentation clips scripts/docs-images.nu renders.
            imagemagick
            libwebp
            # Encodes the website's clips as MP4.
            ffmpeg-headless
            # Link and bind the website's wasm backdrop demo (`just web-demo`). wasm-bindgen's CLI
            # must match the wasm-bindgen in Cargo.lock.
            lld
            wasm-bindgen-cli_0_2_130
          ]
          ++ config.pre-commit.settings.enabledPackages;
        # The captions' typeface, the same on every Mac.
        DUPIN_CAPTION_FONT = "${pkgs.inter}/share/fonts/truetype/InterVariable.ttf";
        # Installs the pre-commit and pre-push hooks from nix/git-hooks.nix.
        shellHook = config.gitHooks.shellHook;
      };
    };
}
