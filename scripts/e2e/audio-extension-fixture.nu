# The Audio example, installed as a person installs an example: its folder in the extensions
# folder, nothing granted.
export def prepare-audio-extension [out: path] {
    let target = $out | path join config dupin extensions audio
    mkdir $target
    let example = $env.PWD | path join examples extensions audio
    cp ($example | path join package.json) $target
    cp ($example | path join main.ts) $target
}
