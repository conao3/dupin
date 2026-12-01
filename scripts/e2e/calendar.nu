use driver.nu [
    DUPIN
    poll
    press
    evidence
    type-text
]

# Calendar search over the fixture events a recording shows: Design review's Google Meet call,
# which Dupin found in its notes, is tagged on the row and joined from ⌘K, and the browser opens
# the meeting though the extension only ever held a `held://` link to it.
export def calendar-stage [out: path] {
    type-text $out calendar-keyword 'cal ' | ignore
    let found = {|r| $r.ok and $r.data?.match?.ref_id? != null }
    poll $out calendar-review $found find --app $DUPIN --name 'Design review' --first | ignore
    poll $out calendar-provider $found find --app $DUPIN --name 'Google Meet' --first | ignore
    evidence $out calendar-events

    press $out calendar-select-review down | ignore
    press $out calendar-actions cmd+k | ignore
    let action = {|r| $r.ok and $r.data?.match? != null }
    poll $out calendar-join-action $action find --app $DUPIN --role statictext --name 'Join Meeting' --exact --first | ignore
    poll $out calendar-open-action $action find --app $DUPIN --role statictext --name 'Open in Calendar' --exact --first | ignore
    evidence $out calendar-actions

    # The check is what Dupin controls: in a recording it traces a held link's host once macOS
    # has taken the link, and only then. Which app opens it, a browser or a router in front of
    # one, is the Mac's choice, so the screenshot shows whatever came to the front.
    let log = $out | path join dupin.log
    let line = 'dupin-trace: held link opened host=meet.google.com'
    let opened = held-links-opened $log $line
    press $out calendar-join return | ignore
    mut tries = 30
    while (held-links-opened $log $line) <= $opened {
        $tries -= 1
        if $tries == 0 { error make {msg: $"timed out waiting for ($line) in ($log)"} }
        sleep 1sec
    }
    sleep 2sec
    let front = ^osascript -e 'tell application "System Events" to get name of first application process whose frontmost is true' | str trim
    evidence $out calendar-joined --app $front
}

# How many lines of the log are exactly `line`.
def held-links-opened [log: path, line: string]: nothing -> int {
    open --raw $log | lines | where $it == $line | length
}
