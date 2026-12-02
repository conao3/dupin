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
            (rustToolchain.override (old: {
              extensions = old.extensions ++ [
                "rust-src"
                "rust-analyzer"
              ];
            }))
            nushell
            nodejs
            config.packages.rolldown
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
            oxipng
            imagemagick
            libwebp
            ffmpeg-headless
            lld
            wasm-bindgen-cli_0_2_130
          ]
          ++ config.pre-commit.settings.enabledPackages;
        DUPIN_CAPTION_FONT = "${pkgs.inter}/share/fonts/truetype/InterVariable.ttf";
        shellHook = config.gitHooks.shellHook;
      };
    };
}
