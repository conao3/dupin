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
use ../e2e-state.nu [has-match is-focused-query]

# An extension action that hides the panel leaves its keyword, so the panel opens next on the
# main search, as copying and Esc leave it.
export def extension-hide-stage [out: path] {
    let log = $out | path join dupin.log
    let absent = {|r| $r.ok and $r.data?.match? == null }
    (poll
		$out
		extension-hide-chip-before
		{|r| has-match $r }
		find --app $DUPIN --role statictext --name 'E2E Image Output' --exact --first
	) | ignore
    press $out extension-hide-open-actions cmd+k | ignore
    type-text $out extension-hide-filter 'close e2e' | ignore
    (poll
		$out
		extension-hide-action
		{|r| (has-match $r) and $r.data.match.name == 'Close E2E panel ↩' }
		find --app $DUPIN --role button --name '↩' --first
	) | ignore
    let closed = log-count $log 'dupin-trace: panel closed '
    press $out extension-hide-run return | ignore
    wait-for-log --after $closed $log 'dupin-trace: panel closed '

    press $out extension-hide-summon alt+space | ignore
    (poll
		$out
		extension-hide-field
		{|r| is-focused-query $r '' }
		find --app $DUPIN --role textfield --first
	) | ignore
    (poll
		$out
		extension-hide-chip-after
		$absent
		find --app $DUPIN --role statictext --name 'E2E Image Output' --exact --first
	) | ignore
    evidence $out extension-hide-reopened
}
