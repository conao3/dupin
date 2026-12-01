{
  lib,
  stdenvNoCC,
  fetchurl,
  makeWrapper,
  openssh,
  rsync,
}:
let
  version = "0.7.54";
in
stdenvNoCC.mkDerivation {
  pname = "blacksmith";
  inherit version;

  src = fetchurl {
    url = "https://clireleases.blacksmith.sh/cli/v${version}/darwin/arm64/blacksmith";
    sha256 = "384e2275afc3336c0484014d0f46c4b5621828b3e0c5371db951a9bf8b207233";
  };

  dontUnpack = true;
  nativeBuildInputs = [ makeWrapper ];

  installPhase = ''
    runHook preInstall
    install -Dm755 $src $out/libexec/blacksmith
    makeWrapper $out/libexec/blacksmith $out/bin/blacksmith \
      --set BLACKSMITH_DISABLE_AUTO_UPDATE 1 \
      --prefix PATH : ${
        lib.makeBinPath [
          openssh
          rsync
        ]
      }
    runHook postInstall
  '';

  meta = {
    description = "Blacksmith CLI for testboxes";
    homepage = "https://docs.blacksmith.sh";
    mainProgram = "blacksmith";
    platforms = [ "aarch64-darwin" ];
    sourceProvenance = [ lib.sourceTypes.binaryNativeCode ];
  };
}
