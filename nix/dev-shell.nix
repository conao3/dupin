{
  perSystem =
    {
      config,
      pkgs,
      rustToolchain,
      ...
    }:
    let
      rustWithEditorSupport = rustToolchain.override (old: {
        extensions = old.extensions ++ [
          "rust-src"
          "rust-analyzer"
        ];
      });
      extensionAuthoring = [
        config.packages.rolldown
        pkgs.typescript
      ];
      formatters = with pkgs; [
        nufmt
        config.treefmt.build.wrapper
        typos
        oxfmt
        actionlint
        zizmor
        gitleaks
      ];
      docsImageEncoders = with pkgs; [
        oxipng
        imagemagick
        libwebp
        ffmpeg-headless
      ];
      webDemoLinkers = with pkgs; [
        lld
        wasm-bindgen-cli_0_2_130
      ];
    in
    {
      devShells.default = pkgs.mkShell {
        inputsFrom = [ config.packages.dupin.baseline ];
        packages =
          with pkgs;
          [
            rustWithEditorSupport
            nushell
            nodejs
            config.packages.pnpm
            config.packages.blacksmith
            just
            config.packages.cargo-hawk
          ]
          ++ extensionAuthoring
          ++ formatters
          ++ docsImageEncoders
          ++ webDemoLinkers
          ++ config.pre-commit.settings.enabledPackages;
        DUPIN_CAPTION_FONT = "${pkgs.inter}/share/fonts/truetype/InterVariable.ttf";
        shellHook = config.gitHooks.shellHook;
      };
    };
}
