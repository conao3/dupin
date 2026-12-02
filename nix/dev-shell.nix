{ lib, ... }:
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
            just
          ]
          ++ lib.optionals stdenv.hostPlatform.isDarwin [
            config.packages.blacksmith
            config.packages.cargo-hawk
          ]
          ++ extensionAuthoring
          ++ formatters
          ++ docsImageEncoders
          ++ webDemoLinkers
          ++ config.pre-commit.settings.enabledPackages;
        DUPIN_CAPTION_FONT = "${pkgs.inter}/share/fonts/truetype/InterVariable.ttf";
        shellHook =
          config.gitHooks.shellHook
          + lib.optionalString pkgs.stdenv.hostPlatform.isLinux ''
            export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="''${CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS-} -C link-arg=-Wl,-rpath,${lib.makeLibraryPath config.packages.dupin.baseline.runtimeLibraries}"
          '';
      };
    };
}
