use driver.nu [
    summon
    DUPIN
    log-count
    poll
    press
    evidence
    type-text
    wait-for-log
]
use ../e2e-state.nu [has-match is-focused-query]

export def reminders-stage [out: path] {
    let log = $out | path join dupin.log
    let ready = {|r| $r.ok and $r.data?.match?.ref_id? != null }
    summon $out reminders-summon | ignore
    (poll
		$out
		reminders-field
		{|r| is-focused-query $r '' }
		find --app $DUPIN --role textfield --first
	) | ignore
    type-text $out reminders-keyword 'rem ' | ignore
    poll $out reminders-enable $ready find --app $DUPIN --name 'Turn on Reminders' --first | ignore
    press $out reminders-turn-on return | ignore
    (poll
		$out
		reminders-read-consent
		{|r| has-match $r }
		find --app $DUPIN --name "Allow Reminders to read your reminders that aren't completed?" --exact --first
	) | ignore
    sleep 500ms
    evidence $out reminders-read-consent
    let closed = log-count $log 'dupin-trace: panel closed '
    press $out reminders-close escape | ignore
    wait-for-log --after $closed $log 'dupin-trace: panel closed '
}
