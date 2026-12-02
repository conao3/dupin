{
  lib,
  writeShellScriptBin,
  nodejs,
  rolldown,
}:
writeShellScriptBin "rolldown" ''
  exec ${lib.getExe nodejs} ${rolldown}/lib/node_modules/rolldown/bin/cli.mjs "$@"
''
