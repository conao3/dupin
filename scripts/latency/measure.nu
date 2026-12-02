const HARNESS = path self
const CLIPBOARD = path self ../fixtures/clipboard.json

export def measure-all [
    catalogue: record
    bin: path
    settings: record
    --only: string
    --implementation: string
]: nothing -> list<record> {
    let jobs = $catalogue.scenarios
    | where {|scenario| $only == null or ($scenario.id | str contains $only) }
    | each {|scenario|
        let implementations = $catalogue.features | get $scenario.feature
        $implementations
        | columns
        | where {|label| $implementation == null or $label == $implementation }
        | each {|label|
            $scenario | insert implementation $label | insert setup (resolve $implementations $label)
        }
    }
    | flatten
    if ($jobs | is-empty) {
        error make {msg: "no scenario matches"}
    }
    let tmp = mktemp --directory
    let measured = 1..$settings.runs | each {|run|
        $jobs | enumerate | each {|job|
            let name = $"($job.item.id) [($job.item.implementation)]"
            print --stderr $"run ($run)/($settings.runs): ($name)"
            let dir = $tmp | path join $"($job.item.id)-($job.item.implementation)-($run)"
            {job: $job.index, run: (measure $bin $job.item $settings $dir)}
        }
    } | flatten
    rm --recursive $tmp
    $jobs | enumerate | each {|job|
        summarize $job.item ($measured | where job == $job.index | get run)
        | insert benchmark (fingerprint $job.item $settings)
    }
}

export def fingerprint [scenario: record, settings: record]: nothing -> string {
    {
        harness: (
            open --raw $HARNESS
            | lines
            | where {|line| ($line | str trim) != "" }
            | str join "\n"
            | hash sha256
        )
        clipboard: (open --raw $CLIPBOARD | hash sha256)
        prefix: $scenario.prefix
        typed: $scenario.typed
        settings: ($settings | select samples warmup runs gap_ms fps)
    }
    | to json --raw
    | hash sha256
}

export def resolve [implementations: record, label: string]: nothing -> record {
    let own = $implementations | get $label
    if $own.extends? == null {
        return $own
    }
    let base = resolve $implementations $own.extends
    let settings = $base.settings? | default {} | merge deep ($own.settings? | default {})
    $base | merge ($own | reject extends) | upsert settings $settings
}

def measure [
    bin: path
    job: record
    settings: record
    dir: path
]: nothing -> record {
    mkdir $dir
    let gap = $settings.gap_ms / 1000
    let per_pass = $job.typed | split chars | length
    let passes = $settings.warmup + ($settings.samples / $per_pass | math ceil)
    let script = typing-script $job $passes $gap
    let script_path = $dir | path join script.json
    {events: $script.events} | to json | save $script_path
    let config = $dir | path join config
    mkdir ($config | path join dupin)
    let target = $config | path join dupin config.toml
    if $job.setup.settings? == null {
        cp $job.setup.config $target
    } else {
        open $job.setup.config | merge deep $job.setup.settings | to toml | save $target
    }
    if $job.setup.extensions? != null {
        cp --recursive $job.setup.extensions ($config | path join dupin extensions)
    }
    let enables = $job.setup.enables? | default []
    if ($enables | is-not-empty) {
        enabled-grants $enables | save ($config | path join dupin extension-grants.toml)
    }
    let log = $dir | path join samples.jsonl
    let env_vars = {
        HOME: $dir
        XDG_CONFIG_HOME: $config
        XDG_DATA_HOME: ($dir | path join data)
        DUPIN_LATENCY: $log
        DUPIN_HEADLESS_CLIPBOARD: $CLIPBOARD
    }
    let result = with-env $env_vars {
        ^$bin --script $script_path --realtime --fps $settings.fps --tree ($dir | path join tree.json) --at mark:end
        | complete
    }
    if $result.exit_code != 0 {
        error make {msg: $"($bin) failed on ($job.id):\n($result.stderr)"}
    }
    let lines = open --raw $log | lines | each { from json }
    let measured = $script.keys | skip ($settings.warmup * $per_pass) | first $settings.samples
    let matched = $measured | each {|t|
        $lines | where {|line| $line.t >= $t - 1e-6 and $line.t < $t + $gap / 2 } | get 0?
    }
    let unseen = $matched | where $it == null | length
    if $unseen > 0 {
        error make {
            msg: $"($job.id): ($unseen) measured keypresses left no sample; is ($bin) built with the latency probe?"
        }
    }
    let superseded = $matched | where superseded? == true
    if ($superseded | length) * 100 > ($matched | length) {
        error make {
            msg: $"($job.id): ($superseded | length) of ($matched | length) keypresses were typed over before their results showed; raise --gap"
        }
    }
    let provider = $job.setup.provider
    let package = $job.setup.package?
    let missed = unanswered $matched $provider $per_pass --package $package
    if $missed > 0 {
        let answerer = if $package == null { "Dupin itself" } else { $"package ($package)" }
        error make {
            msg: $"($job.id) [($job.implementation)]: ($missed) measured keypresses did not search ($provider) as answered by ($answerer), or ended a pass without its rows; the scenario does not reach its feature"
        }
    }
    let off = unenabled $matched $enables $per_pass
    if $off > 0 {
        error make {
            msg: $"($job.id) [($job.implementation)]: ($off) passes ended without rows from or composed by ($enables | str join ', '); the packages it enables are not on"
        }
    }
    let samples = $matched | where superseded? != true
    {
        commands: ($samples | get command | uniq)
        samples: ($samples | length)
        superseded: ($superseded | length)
        total_ms: ($samples | get total_ms | percentiles)
        stages: (
            stage-names
            | each {|stage| {$stage: ($samples | get $stage | percentiles)} }
            | into record
        )
    }
}

export def unanswered [
    samples: list<record>
    provider: string
    per_pass: int
    --package: string
]: nothing -> int {
    $samples
    | enumerate
    | where {|it| $it.item.superseded? != true }
    | where {|it|
        let answerer = $it.item.packages?
        | default {}
        | transpose name package
        | where name == $provider
        | get 0?.package?
        let searched = $provider in ($it.item.searched? | default []) and $answerer == $package
        let shown = $it.item.shown?
        | default {}
        | transpose name rows
        | where name == $provider and rows > 0
        | is-not-empty
        let ends_pass = ($it.index + 1) mod $per_pass == 0
        not $searched or ($ends_pass and not $shown)
    }
    | length
}

export def enabled-grants [packages: list<string>]: nothing -> string {
    {
        version: 1
        packages: ($packages | each {|package| {$package: {enabled: true}} } | into record)
    }
    | to toml
}

export def unenabled [samples: list<record>, packages: list<string>, per_pass: int]: nothing -> int {
    if ($packages | is-empty) {
        return 0
    }
    $samples
    | enumerate
    | where {|it| ($it.index + 1) mod $per_pass == 0 and $it.item.superseded? != true }
    | where {|it|
        let present = ($it.item.packages? | default {} | values) ++ ($it.item.composed? | default [])
        $packages | any {|package| $package not-in $present }
    }
    | length
}

export def stage-names []: nothing -> list<string> {
    [dispatch_ms provider_ms merge_ms layout_ms]
}

export def typing-script [job: record, count: int, gap: float]: nothing -> record {
    let typed = $job.typed | split chars
    let prefix = $job.prefix | split chars
    let pass_length = ($typed | length) + 1
    let start = 0.3
    let passes = 0..<$count | each {|pass|
        let t0 = $start + $pass * $pass_length * $gap
        let reset = [
            {t: $t0, type: key, name: a, cmd: true}
            {t: $t0, type: key, name: Backspace}
            {t: $t0, type: key, name: Backspace}
        ]
        let prefix_keys = $prefix | each {|ch| {t: $t0, type: type, text: $ch} }
        let keys = $typed | enumerate | each {|it| {t: ($t0 + (1 + $it.index) * $gap), type: type, text: $it.item} }
        {events: ($reset ++ $prefix_keys ++ $keys), keys: ($keys | get t)}
    }
    let end = $start + $count * $pass_length * $gap + $gap
    {
        events: (
            $passes
            | get events
            | flatten
            | append {t: $end, type: mark, name: end}
        )
        keys: ($passes | get keys | flatten)
    }
}

export def percentiles []: list<number> -> record {
    let sorted = $in | sort
    let count = $sorted | length
    let at = {|p|
        $sorted | get ([
            ((($count * $p) | math ceil) - 1)
            0
        ] | math max)
    }
    {
        p50: (do $at 0.5)
        p95: (do $at 0.95)
        p99: (do $at 0.99)
    }
}

def summarize [job: record, runs: list<record>]: nothing -> record {
    let median = {|get_value|
        $runs | each $get_value | math median
    }
    {
        id: $job.id
        feature: $job.feature
        implementation: $job.implementation
        prefix: $job.prefix
        typed: $job.typed
        provider: $job.setup.provider
        package: $job.setup.package?
        enables: $job.setup.enables?
        budget_ms: $job.setup.budget_ms?
        commands: (
            $runs
            | get commands
            | flatten
            | uniq
        )
        samples: ($runs | get samples | math sum)
        superseded: ($runs | get superseded | math sum)
        p50_ms: (do $median {|run| $run.total_ms.p50 })
        p95_ms: (do $median {|run| $run.total_ms.p95 })
        p99_ms: (do $median {|run| $run.total_ms.p99 })
        stages: (stage-names | each {|stage|
            {
                $stage: {
                    p50: (do $median {|run| $run.stages | get $stage | get p50 })
                    p95: (do $median {|run| $run.stages | get $stage | get p95 })
                }
            }
        } | into record)
        runs: ($runs | each {|run| $run.total_ms })
    }
}
