{ craneLib }:
let
  outputHashes = {
    "git+https://github.com/anomalyco/rune?rev=9d01cca8194c3d052bb04d4c7ef629382870223d#9d01cca8194c3d052bb04d4c7ef629382870223d" =
      "sha256-293I40fUTkSUe/ct+ntw3JyuDWuY17OOF3OSv7mYzR0=";
    "git+https://github.com/dupinapp/winit?rev=16ca2266bf34b186f787cdfb400fe3e5f2fca0d9#16ca2266bf34b186f787cdfb400fe3e5f2fca0d9" =
      "sha256-lVADOI+NZIjON1+wzgJeqZwBH0Tl3tXOpZyyZ8sZLvY=";
  };
  lockedGitSources = builtins.filter (source: builtins.substring 0 4 source == "git+") (
    map (package: package.source or "") (builtins.fromTOML (builtins.readFile ../Cargo.lock)).package
  );
  unhashed = builtins.filter (source: !(outputHashes ? ${source})) lockedGitSources;
in
assert
  unhashed == [ ]
  || throw ''
    nix/cargo-vendor.nix has no hash for ${builtins.head unhashed}.
    For Rune, run `nu scripts/update-rune.nu`; for another Git source, add it to outputHashes
    with the hash "" and build .#dupin, and Nix prints the hash to use.
  '';
craneLib.vendorCargoDeps {
  cargoLock = ../Cargo.lock;
  inherit outputHashes;
  overrideVendorGitCheckout =
    _: drv:
    drv.overrideAttrs (old: {
      preInstall = (old.preInstall or "") + ''
        find . -name Cargo.toml.orig -delete
      '';
    });
}
