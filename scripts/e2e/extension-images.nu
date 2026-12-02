use driver.nu [
    summon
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

export def extension-images-stage [out: path] {
    let log = $out | path join dupin.log
    let result = {|r| $r.ok and $r.data?.match?.ref_id? != null }
    let text_ready = {|r| $r.ok and $r.data?.match? != null }
    let image_row_ready = {|r|
        if not ($r.ok and $r.data?.match? != null) { return false }
        let consent = ad $out extension-images-pending-consent find --app $DUPIN --name 'Allow E2E Image Output to' --first
        $consent.data?.match? == null
    }
    summon $out extension-images-summon | ignore
    (poll
		$out
		extension-images-field
		{|r| is-focused-query $r '' }
		find --app $DUPIN --role textfield --first
	) | ignore
    type-text $out extension-images-query 'e2eimage svg' | ignore
    (poll
		$out
		extension-images-enable
		$result
		find --app $DUPIN --name 'Turn on E2E Image Output' --first
	) | ignore
    press $out extension-images-enable return | ignore
    (poll
		$out
		extension-images-storage-consent
		$result
		find --app $DUPIN --name 'Allow E2E Image Output to' --first
	) | ignore
    press $out extension-images-allow-storage return | ignore
    (poll
		$out
		extension-images-row
		$image_row_ready
		find --app $DUPIN --role statictext --name 'SVG preview' --exact --first
	) | ignore
    sleep 500ms
    evidence $out extension-svg-preview

    press $out extension-images-open-actions cmd+k | ignore
    (poll
		$out
		extension-images-copy-action
		$text_ready
		find --app $DUPIN --role statictext --name 'Copy SVG to clipboard' --exact --first
	) | ignore
    press $out extension-images-copy return | ignore
    let clipboard_consent = (poll
		$out
		extension-images-clipboard-consent
		$result
		find --app $DUPIN --name 'Allow E2E Image Output to' --first
	)
    let allowed = ad $out extension-images-allow-clipboard click $clipboard_consent.data.match.ref_id
    if not $allowed.ok { error make {msg: 'Could not allow E2E Image Output to write to the clipboard'} }
    (poll
		$out
		extension-images-row-after-consent
		$image_row_ready
		find --app $DUPIN --role statictext --name 'SVG preview' --exact --first
	) | ignore
    let closed = log-count $log 'dupin-trace: panel closed '
    press $out extension-images-open-actions-again cmd+k | ignore
    (poll
		$out
		extension-images-copy-action-again
		$text_ready
		find --app $DUPIN --role statictext --name 'Copy SVG to clipboard' --exact --first
	) | ignore
    press $out extension-images-copy-svg return | ignore
    poll $out extension-images-toast $text_ready find --app $DUPIN --name 'Copied SVG to clipboard' --exact --first | ignore
    if (log-count $log 'dupin-trace: panel closed ') != $closed {
        error make {msg: 'A toast action unexpectedly closed the panel'}
    }
    let actual_svg = ^swift -e 'import AppKit; if let data = NSPasteboard.general.data(forType: NSPasteboard.PasteboardType("public.svg")), let text = String(data: data, encoding: .utf8) { print(text) }' | str trim
    let expected_svg = '<svg xmlns="http://www.w3.org/2000/svg" width="128" height="128" viewBox="0 0 128 128"><rect width="128" height="128" rx="24" fill="#147d64"/><path d="M32 66l22 22 44-48" fill="none" stroke="#fff" stroke-linecap="round" stroke-linejoin="round" stroke-width="12"/></svg>'
    if $actual_svg != $expected_svg {
        error make {
            msg: 'The SVG clipboard data did not match the image written by the extension'
        }
    }
}
