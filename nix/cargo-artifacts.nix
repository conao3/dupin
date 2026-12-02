{
  pkgs,
  rustToolchain,
  crane,
  native,
  rolldown,
  cargo-hawk,
}:
let
  inherit (native.passthru)
    commonArgs
    packagingArgs
    cargoSrc
    bundleSrc
    ;
  vendored = native.passthru.cargoVendorDir;
  craneLib = (crane.mkLib pkgs).overrideScope (
    _: prev: {
      buildDepsOnly = args: prev.buildDepsOnly (args // { version = "0.0.0"; });
      cargo = pkgs.buildPackages.cargo-auditable-cargo-wrapper.override {
        cargo = rustToolchain;
        inherit (pkgs) cargo-auditable;
      };
      rustc = rustToolchain;
      clippy = rustToolchain;
      rustfmt = rustToolchain;
    }
  );
  cargoVendorDir = pkgs.runCommand "dupin-cargo-vendor-config" { } ''
    mkdir -p "$out"
    # Per-crate links let Crane remove references to the original source store path.
    for source in ${vendored}/*/; do
      index="$out/$(basename "$source")"
      mkdir -p "$index"
      for crate in "$source"*; do
        ln -s "$(readlink -f "$crate")" "$index/"
      done
    done
    substitute ${vendored}/config.toml "$out/config.toml" \
      --replace-fail ${vendored} "$out"
    cat >> "$out/config.toml" <<'EOF'

    [build]
    target = "${pkgs.stdenv.hostPlatform.rust.rustcTarget}"

    [target."${pkgs.stdenv.hostPlatform.rust.rustcTarget}"]
    linker = "${pkgs.stdenv.cc}/bin/cc"
    rustflags = [ "-Cforce-frame-pointers=yes" ]

    # Every dev build here is a check, and the checks never read debug info: a failing test
    # still prints where it panicked. Without it, the debug dependency output each lockfile
    # change adds to CI's cache is half the size. The dependencies need their own entry, as
    # Cargo.toml's override for them outranks the profile's own setting.
    [profile.dev]
    debug = false

    [profile.dev.package."*"]
    debug = false
    EOF
  '';
  baseArgs = builtins.removeAttrs commonArgs [ "cargoDeps" ] // {
    src = cargoSrc;
    inherit cargoVendorDir;
    prePatch = ''
      export NIX_RUSTFLAGS="''${NIX_RUSTFLAGS-} --remap-path-prefix=${cargoVendorDir}=/vendor"
    '';
    env.CARGO_PROFILE_RELEASE_STRIP = "false";
  };
  releaseArgs = baseArgs // {
    CARGO_PROFILE = "release";
    cargoExtraArgs = "--offline --locked --package dupin";
    doCheck = false;
  };
  debugArgs = baseArgs // {
    CARGO_PROFILE = "dev";
    cargoExtraArgs = "--offline --locked --workspace";
    nativeBuildInputs = commonArgs.nativeBuildInputs or [ ];
  };
  latencyArgs = baseArgs // {
    pname = "dupin-latency";
    CARGO_PROFILE = "latency";
    cargoExtraArgs = "--offline --locked --package dupin";
    doCheck = false;
  };
  releaseArtifacts = craneLib.buildDepsOnly releaseArgs;
  debugArtifacts = craneLib.buildDepsOnly debugArgs;
  lintAndTest = craneLib.mkCargoDerivation (
    debugArgs
    // {
      pname = "dupin-lint-and-test";
      cargoArtifacts = debugArtifacts;
      nativeBuildInputs =
        debugArgs.nativeBuildInputs
        ++ [
          pkgs.git
          rolldown
        ]
        ++ pkgs.lib.optional pkgs.stdenv.hostPlatform.isLinux pkgs.curl;
      buildPhaseCargoCommand = ''
        cargo clippy --workspace --all-targets --offline --locked --config 'build.warnings="deny"'
      '';
      checkPhaseCargoCommand = "TZ=UTC cargo test --workspace --offline --locked";
      doCheck = true;
      doInstallCargoArtifacts = false;
      installPhaseCommand = "touch $out";
    }
  );
  hawkArgs = baseArgs // {
    pname = "dupin-hawk";
    nativeBuildInputs = [ cargo-hawk ];
    doCheck = false;
  };
  hawkDepsConfig = pkgs.writeText "hawk.toml" ''
    [[production]]
    package = "dupin"
    bin = "dupin"
    reason = "the dependency build"
  '';
  hawkArtifacts = craneLib.buildDepsOnly (
    hawkArgs
    // {
      buildPhaseCargoCommand = "cargo-hawk check --manifest-path Cargo.toml --config ${hawkDepsConfig}";
    }
  );
  hawk = craneLib.mkCargoDerivation (
    hawkArgs
    // {
      nativeBuildInputs = hawkArgs.nativeBuildInputs ++ [ pkgs.nushell ];
      postPatch = ''
        cp ${../hawk.toml} hawk.toml
      '';
      buildPhaseCargoCommand = "nu ${../scripts/hawk.nu}";
      cargoArtifacts = hawkArtifacts;
      doInstallCargoArtifacts = false;
      installPhaseCommand = "touch $out";
    }
  );
  cargoBinary = craneLib.buildPackage (
    releaseArgs
    // {
      cargoArtifacts = releaseArtifacts;
      dontStrip = true;
      doRemapPathPrefix = false;
    }
  );
  releaseBinary = craneLib.buildPackage (
    releaseArgs
    // {
      cargoArtifacts = releaseArtifacts;
      dontStrip = true;
      doRemapPathPrefix = false;
      env = releaseArgs.env // {
        DUPIN_TELEMETRY_ENDPOINT = "https://telemetry.dupin.app/v1/ping";
      };
    }
  );
  latencyBinary = craneLib.buildPackage (
    latencyArgs
    // {
      cargoArtifacts = craneLib.buildDepsOnly latencyArgs;
      postInstall = ''
        contents="$out/Dupin.app/Contents"
        mkdir -p "$contents/MacOS" "$contents/Resources"
        mv "$out/bin/dupin" "$contents/MacOS/dupin"
        cp -R extensions "$contents/Resources/extensions"
        ln -s ../Dupin.app/Contents/MacOS/dupin "$out/bin/dupin"
      '';
    }
  );
  searchQualityBinary = craneLib.buildPackage (
    debugArgs
    // {
      pname = "dupin-search-quality";
      cargoArtifacts = debugArtifacts;
      cargoExtraArgs = "--offline --locked --package dupin-search-quality";
      doCheck = false;
    }
  );
  app =
    binary: passthru:
    pkgs.stdenv.mkDerivation (
      packagingArgs
      // {
        inherit (commonArgs) pname version;
        inherit passthru;
        src = bundleSrc;
        dontConfigure = true;
        dontBuild = true;
        installPhase = ''
          runHook preInstall
          mkdir -p "$out/bin"
          install -m755 ${binary}/bin/dupin "$out/bin/dupin"
          runHook postInstall
        '';
      }
    );
in
app cargoBinary {
  inherit
    commonArgs
    packagingArgs
    releaseArtifacts
    debugArtifacts
    lintAndTest
    hawkArtifacts
    hawk
    cargoVendorDir
    cargoBinary
    latencyBinary
    searchQualityBinary
    ;
  inherit (commonArgs) cargoDeps;
  inherit (native) bundledExtensions thirdPartyNotices;
  baseline = native;
  release = app releaseBinary { };
}
