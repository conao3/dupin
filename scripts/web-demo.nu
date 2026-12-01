# Builds the website's wasm demos as static folders, one per demo under `out`: each one's wasm,
# its JavaScript bindings, and the Inter faces Rune fetches from beside them. The launcher and
# backdrop demo (crates/dupin-web) goes in `out`/launcher and the Appearance settings demo
# (crates/dupin-web-appearance) in `out`/appearance, since each is its own Rune app with its own
# app.js.

def main [out: string = "website/public/demo"] {
    demo dupin-web ($out | path join launcher)
    demo dupin-web-appearance ($out | path join appearance)
}

def demo [package: string, out: string] {
    cargo build -p $package --target wasm32-unknown-unknown --profile web
    let wasm = $"target/wasm32-unknown-unknown/web/($package | str replace --all '-' '_').wasm"
    (wasm-bindgen --target web --no-typescript --remove-name-section --out-dir $out --out-name app
        $wasm)
    # Rune embeds Inter cut to Latin, Greek and Cyrillic and, once the first frame is up, fetches
    # the full faces from the folder app.js is in.
    let rune = (cargo metadata --format-version 1 --filter-platform wasm32-unknown-unknown
        | from json
        | get packages
        | where name == "rune"
        | first)
    let faces = $rune.manifest_path | path dirname | path join assets web
    for face in [Inter-Regular.ttf Inter-Medium.ttf Inter-SemiBold.ttf] {
        cp ($faces | path join $face) $out
    }
    let wasm = $out | path join app_bg.wasm
    let gzip = open --raw $wasm | gzip -9 | bytes length
    print $"Built ($out): wasm (ls $wasm | get 0.size), ($gzip | into filesize) gzipped"
}
