export def prepare-image-extension [out: path] {
    let target = $out | path join config dupin extensions e2e-image-output
    mkdir $target
    let fixture = $env.PWD | path join scripts e2e fixtures image-output
    cp ($fixture | path join package.json) $target
    cp ($fixture | path join main.js) $target
}
