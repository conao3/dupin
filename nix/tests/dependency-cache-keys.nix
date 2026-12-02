{
  lib,
  pkgs,
  rustToolchain,
  crane,
  native,
  cargo-hawk,
  rolldown,
}:
let
  artifacts =
    version:
    (import ../cargo-artifacts.nix {
      inherit
        pkgs
        rustToolchain
        crane
        cargo-hawk
        rolldown
        ;
      native = native // {
        passthru = native.passthru // {
          commonArgs = native.passthru.commonArgs // {
            inherit version;
          };
        };
      };
    }).passthru;
  dependencyOutputs =
    dupin:
    {
      release = dupin.releaseArtifacts.outPath;
      debug = dupin.debugArtifacts.outPath;
    }
    // lib.optionalAttrs pkgs.stdenv.hostPlatform.isDarwin {
      hawk = dupin.hawkArtifacts.outPath;
      latency = dupin.latencyBinary.cargoArtifacts.outPath;
    };
  current = dependencyOutputs (artifacts native.passthru.commonArgs.version);
  bumped = dependencyOutputs (artifacts "999.0.0");
in
assert current == bumped;
pkgs.runCommand "dupin-dependency-cache-keys" { } "touch $out"
