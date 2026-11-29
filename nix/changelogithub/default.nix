{
  lib,
  stdenvNoCC,
  fetchPnpmDeps,
  pnpmConfigHook,
  pnpm_12,
  nodejs,
  makeWrapper,
  git,
}:
stdenvNoCC.mkDerivation (finalAttrs: {
  pname = "changelogithub";
  version = (lib.importJSON ./package.json).dependencies.changelogithub;

  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [
      ./package.json
      ./pnpm-lock.yaml
      ./pnpm-workspace.yaml
    ];
  };

  pnpmDeps = fetchPnpmDeps {
    inherit (finalAttrs) pname version src;
    pnpm = pnpm_12;
    fetcherVersion = 5;
    hash = "sha256-zrcP76/Obonr6HYJ/ExMFcHpqsp1j2+R/1Q9rGp2FQ4=";
  };

  nativeBuildInputs = [
    nodejs
    pnpm_12
    pnpmConfigHook
    makeWrapper
  ];

  dontBuild = true;

  installPhase = ''
    runHook preInstall
    mkdir -p $out/lib
    cp -r node_modules $out/lib/node_modules
    makeWrapper ${lib.getExe nodejs} $out/bin/changelogithub \
      --add-flags $out/lib/node_modules/changelogithub/dist/cli.mjs \
      --prefix PATH : ${lib.makeBinPath [ git ]}
    runHook postInstall
  '';

  meta = {
    description = "Generate GitHub release notes from Conventional Commits";
    homepage = "https://github.com/antfu/changelogithub";
    license = lib.licenses.mit;
    mainProgram = "changelogithub";
  };
})
