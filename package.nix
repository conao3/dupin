{
  lib,
  runCommand,
  rustPlatform,
  cargoVendorDir,
  resvg,
  oxipng,
  python3Packages,
  inter,
  cargo-about,
  nushell,
  stdenv,
  pkg-config,
  libxkbcommon,
  wayland,
  vulkan-loader,
  libx11,
  libxcursor,
  libxi,
  libxrandr,
  libxcb,
  fontconfig,
}:
let
  root = ./.;
  version = lib.fileContents (root + /VERSION);

  testFixtures = [
    (root + /examples/shaders)
    (root + /examples/extensions)
    (root + /scripts/search-quality)
    (root + /telemetry/src/v1/ping-schema.gen.ts)
  ];
  cargoFiles = lib.fileset.unions (
    [
      (root + /Cargo.toml)
      (root + /Cargo.lock)
      (root + /VERSION)
      (root + /rustfmt.toml)
      (root + /clippy.toml)
      (root + /crates)
      (root + /sdk)
      (root + /extensions)
    ]
    ++ testFixtures
  );
  bundleFiles = lib.fileset.unions [
    (root + /packaging)
    (root + /assets/logo/dupin.svg)
    (root + /extensions)
    (root + /crates/dupin-sync/data/eff_large_wordlist.txt)
  ];
  scopesOf =
    capabilities:
    lib.concatLists (
      lib.mapAttrsToList (
        kind: declared:
        if
          lib.elem kind [
            "storage"
            "dictionary"
            "calculator"
            "snippets"
            "calendar"
            "query"
          ]
        then
          [ kind ]
        else if
          lib.elem kind [
            "clipboard"
            "windows"
            "context"
            "apps"
            "audio"
            "contacts"
            "bluetooth"
          ]
        then
          map (access: "${kind}:${access}") declared
        else if kind == "rows" then
          map (rowKind: "rows:${rowKind}") (lib.attrNames declared)
        else if kind == "http" then
          map (entry: "http:${entry.origin}") declared
        else if kind == "files" then
          map (name: "files:${name}") (lib.attrNames declared)
        else if kind == "exec" then
          map (
            name:
            if lib.hasPrefix "@script:" name then
              "script:${lib.removePrefix "@script:" name}"
            else
              "exec:${name}"
          ) (lib.attrNames declared)
        else
          throw "package.nix doesn't know the scope keys of the `${kind}` capability"
      ) capabilities
    );
  bundledExtensions = lib.listToAttrs (
    lib.mapAttrsToList (
      folder: _:
      let
        manifest = lib.importJSON (root + "/extensions/${folder}/package.json");
      in
      lib.nameValuePair manifest.name (scopesOf (manifest.dupin.capabilities or { }))
    ) (lib.filterAttrs (_: type: type == "directory") (builtins.readDir (root + /extensions)))
  );
  cargoSrc = lib.fileset.toSource {
    inherit root;
    fileset = cargoFiles;
  };
  bundleSrc = lib.fileset.toSource {
    inherit root;
    fileset = bundleFiles;
  };
  src = lib.fileset.toSource {
    inherit root;
    fileset = lib.fileset.unions [
      cargoFiles
      bundleFiles
    ];
  };

  thirdPartyNotices =
    runCommand "dupin-third-party-notices"
      {
        src = lib.fileset.toSource {
          inherit root;
          fileset = lib.fileset.unions [
            cargoFiles
            bundleFiles
            (root + /deny.toml)
          ];
        };
        nativeBuildInputs = [
          rustPlatform.rust.cargo
          cargo-about
          nushell
        ];
      }
      ''
        export HOME=$TMPDIR CARGO_HOME=$TMPDIR/cargo
        mkdir -p $CARGO_HOME
        cp ${cargoVendorDir}/config.toml $CARGO_HOME/config.toml
        nu --no-config-file $src/packaging/notices.nu generate $out
      '';

  cargoDeps = runCommand "dupin-vendor" { } ''
    mkdir -p "$out/.cargo"
    for source in ${cargoVendorDir}/*/; do
      ln -s "$(readlink -f "$source")" "$out/$(basename "$source")"
    done
    substitute ${cargoVendorDir}/config.toml "$out/.cargo/config.toml" \
      --replace-fail ${cargoVendorDir} @vendor@
    cp ${root + /Cargo.lock} "$out/Cargo.lock"
  '';

  commonArgs = {
    pname = "dupin";
    inherit version src cargoDeps;
    prePatch = ''
      export NIX_RUSTFLAGS="''${NIX_RUSTFLAGS-} --remap-path-prefix=$cargoDepsCopy=/vendor"
    '';
  }
  // lib.optionalAttrs stdenv.hostPlatform.isLinux {
    nativeBuildInputs = [ pkg-config ];
    buildInputs = [
      libxkbcommon
      wayland
    ];
  };
  runtimeLibraries = lib.optionals stdenv.hostPlatform.isLinux [
    libxkbcommon
    wayland
    vulkan-loader
    libx11
    libxcursor
    libxi
    libxrandr
    libxcb
    fontconfig
  ];
  stripMachOBinary = {
    stripAllList = [ "Applications/Dupin.app/Contents/MacOS" ];
    stripAllFlags = [ "--strip-all" ];
  };
  macPackaging = stripMachOBinary // {
    nativeBuildInputs = [
      resvg
      oxipng
      python3Packages.icnsutil
    ];
    postInstall = ''
      app=$out/Applications/Dupin.app/Contents
      mkdir -p $app/MacOS
      mv $out/bin/dupin $app/MacOS/dupin
      substitute packaging/Info.plist $app/Info.plist --subst-var-by version ${version}

      # Every size an iconset has: 16 to 512 points, each also at 2x (up to 1024 pixels). The
      # nightly icon's ribbon is text, and the sandbox has no system fonts.
      icns() {
        local iconset
        iconset=$(mktemp -d)
        for size in 16 32 128 256 512; do
          resvg --skip-system-fonts --use-fonts-dir ${inter}/share/fonts -w $size -h $size "$1" $iconset/icon_''${size}x''${size}.png
          resvg --skip-system-fonts --use-fonts-dir ${inter}/share/fonts -w $((size * 2)) -h $((size * 2)) "$1" $iconset/icon_''${size}x''${size}@2x.png
        done
        oxipng -o 4 --nx "$iconset"/*.png
        icnsutil compose --toc "$2" $iconset/*.png
        icnsutil test "$2"
      }
      mkdir -p $app/Resources
      icns assets/logo/dupin.svg $app/Resources/dupin.icns
      # scripts/package-app.nu points a nightly build at this one.
      icns packaging/nightly-icon.svg $app/Resources/dupin-nightly.icns
      cp ${thirdPartyNotices} $app/Resources/ThirdPartyNotices.txt
      cp crates/dupin-sync/data/eff_large_wordlist.txt $app/Resources/eff_large_wordlist.txt
      # Each package folder, without extensions/tsconfig.json, which only the type check reads.
      mkdir $app/Resources/extensions
      for package in extensions/*/; do
        cp -R "''${package%/}" $app/Resources/extensions/
      done
      ln -s $app/MacOS/dupin $out/bin/dupin
    '';
    meta = {
      description = "A lightweight resident launcher for Apple silicon Macs";
      homepage = "https://dupin.app";
      license = lib.licenses.gpl3Plus;
      mainProgram = "dupin";
      platforms = [ "aarch64-darwin" ];
    };
  };
  linuxPackaging = {
    postInstall = ''
      install -Dm644 ${thirdPartyNotices} "$out/share/doc/dupin/ThirdPartyNotices.txt"
    '';
    postFixup = ''
      patchelf --add-rpath ${lib.makeLibraryPath runtimeLibraries} "$out/bin/dupin"
    '';
    meta = macPackaging.meta // {
      description = "A lightweight resident launcher";
      platforms = [ "x86_64-linux" ];
    };
  };
  packagingArgs = if stdenv.hostPlatform.isLinux then linuxPackaging else macPackaging;
in
rustPlatform.buildRustPackage (
  commonArgs
  // packagingArgs
  // {
    nativeBuildInputs =
      (commonArgs.nativeBuildInputs or [ ]) ++ (packagingArgs.nativeBuildInputs or [ ]);
    cargoBuildFlags = [
      "--package"
      "dupin"
    ];
    doCheck = false;
    passthru = {
      inherit
        commonArgs
        packagingArgs
        cargoVendorDir
        cargoSrc
        bundleSrc
        bundledExtensions
        thirdPartyNotices
        runtimeLibraries
        ;
    };
  }
)
