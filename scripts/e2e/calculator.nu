use driver.nu [
    DUPIN
    ad
    log-count
    mentions
    poll
    press
    evidence
    type-text
    wait-for-log
]
use ../e2e-state.nu [has-match is-focused-query]

export def calculator-stage [out: path] {
    let log = $out | path join dupin.log
    type-text $out type-calculator calculator | ignore
    evidence $out typed
    let fully_typed = {|r| $r.ok and $r.data?.match?.value? == 'calculator' }
    poll --tries 5 $out typed-value $fully_typed find --app $DUPIN --role textfield --first
    let title_and_subtitle = 'Calculator /System/Applications'
    let found = {|r| has-match $r }
    poll $out result $found find --app $DUPIN --name $title_and_subtitle --exact --first
    evidence $out results

    press $out preview-shortcut cmd+y | ignore
    wait-for-log $log 'dupin-trace: quick-look shown visible=true key=true'
    evidence $out quick-look
    let left_before = log-count $log 'dupin-trace: key Left '
    let closed_before = log-count $log 'dupin-trace: quick-look picker input visible=false key=false'
    press $out close-preview escape | ignore
    let restored = {|r| is-focused-query $r calculator }
    (poll
        $out
        quick-look-restored
        $restored
        find
        --app
        $DUPIN
        --role
        textfield
        --first
    )
    press $out quick-look-left left | ignore
    wait-for-log --after $left_before $log 'dupin-trace: key Left '
    wait-for-log --after $closed_before $log 'dupin-trace: quick-look picker input visible=false key=false'
    press $out quick-look-right right | ignore
    evidence $out quick-look-restored

    let before = poll $out before-return {|r| $r.ok } list-apps
    if (mentions $before Calculator) {
        error make {
            msg: 'Calculator was running before ↩, so its launch would prove nothing'
        }
    }
    press $out press-return return | ignore
    poll --tries 15 $out opened {|r| $r.ok and (mentions $r Calculator) } list-apps
    evidence $out opened
}
