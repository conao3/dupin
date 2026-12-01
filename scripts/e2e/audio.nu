use driver.nu [
    DUPIN
    ad
    log-count
    poll
    press
    evidence
    type-text
    wait-for-log
]
use ../e2e-state.nu is-focused-query

# Turns the Audio example on, allows it to see the sound devices, and shows what it lists: the
# Output or Input section on a Mac with devices, or, on a runner, which has none, the example's
# own row saying so.
export def audio-stage [out: path] {
    let ready = {|r| $r.ok and $r.data?.match?.ref_id? != null }
    let log = $out | path join dupin.log
    # The stage before leaves the panel open, and the hotkey would close it rather than summon.
    let closed = log-count $log 'dupin-trace: panel closed '
    press $out audio-close-before escape | ignore
    wait-for-log --after $closed $log 'dupin-trace: panel closed '
    press $out audio-summon alt+space | ignore
    (poll
		$out
		audio-field
		{|r| is-focused-query $r '' }
		find --app $DUPIN --role textfield --first
	) | ignore
    type-text $out audio-keyword 'audio ' | ignore
    poll $out audio-enable $ready find --app $DUPIN --name 'Turn on Audio' --first | ignore
    evidence $out audio-turn-on
    press $out audio-turn-on return | ignore
    poll $out audio-consent $ready find --app $DUPIN --name 'Allow Audio to' --first | ignore
    evidence $out audio-consent
    press $out audio-allow return | ignore
    for _ in 1..20 {
        let shown = ['No sound devices' 'Output' 'Input'] | any {|text|
            let reply = ad $out audio-listed find --app $DUPIN --role statictext --name $text --exact --first
            $reply.ok and $reply.data?.match? != null
        }
        if $shown {
            sleep 500ms
            evidence $out audio-devices
            let closed = log-count $log 'dupin-trace: panel closed '
            press $out audio-close escape | ignore
            wait-for-log --after $closed $log 'dupin-trace: panel closed '
            return
        }
        sleep 500ms
    }
    error make {
        msg: 'The Audio example listed nothing after it was allowed to see the sound devices'
    }
}
