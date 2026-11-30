# Builds the website's backdrop demo (crates/dupin-web) as a static folder: the wasm, its
# JavaScript bindings, and the Inter faces Rune fetches from beside them.

def main [out: string = "website/public/demo/launcher"] {
    cargo build -p dupin-web --target wasm32-unknown-unknown --profile web
    (wasm-bindgen --target web --no-typescript --remove-name-section --out-dir $out --out-name app
        target/wasm32-unknown-unknown/web/dupin_web.wasm)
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
