export def prepare-reminders-extension [out: path] {
    let target = $out | path join config dupin extensions reminders
    mkdir $target
    let example = $env.PWD | path join examples extensions reminders
    cp ($example | path join package.json) $target
    cp ($example | path join main.ts) $target
}
