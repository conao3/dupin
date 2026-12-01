use driver.nu [
    DUPIN
    ad
    mentions
    poll
    press
    evidence
    type-text
    wait-frontmost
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

    let before = poll $out calendar-before-join {|r| $r.ok } list-apps
    if (mentions $before Safari) {
        error make {
            msg: 'Safari was running before Join Meeting, so its launch would prove nothing'
        }
    }
    press $out calendar-join return | ignore
    poll $out calendar-after-join {|r| $r.ok and (mentions $r Safari) } list-apps | ignore
    wait-frontmost Safari
    let page = {|r| $r.ok and $r.data?.match? != null }
    poll --tries 20 $out calendar-meet-page $page find --app Safari --text 'meet.google.com' --first | ignore
    evidence $out calendar-joined --app Safari
}
