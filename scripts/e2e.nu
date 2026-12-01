#!/usr/bin/env nix
#! nix shell --inputs-from .. nixpkgs#nushell --command nu
# Drive a built Dupin.app through its accessibility tree with agent-desktop.
# Snapshots hold whatever the panel lists, so run this only on a disposable machine.

use e2e/driver.nu run-suite
use e2e/launcher.nu launcher-stage
use e2e/snapshots.nu snapshot-stage
use e2e/calculator.nu calculator-stage
use e2e/settings.nu settings-stage
use e2e/system-settings.nu system-pane
use e2e/files.nu file-actions-stage
use e2e/scripts.nu scripts-stage
use e2e/extension-images.nu extension-images-stage
use e2e/extension-hide.nu extension-hide-stage
use e2e/audio.nu audio-stage
use e2e/cli.nu cli-stage
use e2e/calendar.nu calendar-stage

# Run the scenario against `app`, keeping each step's last agent-desktop reply, a snapshot and a
# screenshot per stage, and Dupin's log in `out`.
def "main run" [app: path, --out: path = 'target/e2e', --record] {
    run-suite $app $out --record=$record {|out, cli|
        launcher-stage $out
        snapshot-stage $out
        calculator-stage $out
        settings-stage $out
        system-pane $out
        file-actions-stage $out
        scripts-stage $out
        extension-images-stage $out
        extension-hide-stage $out
        audio-stage $out
        with-env {XDG_RUNTIME_DIR: $cli.runtime, XDG_DATA_HOME: $cli.data} { cli-stage $out $cli.binary }
    }
    # Calendar search needs events, which only a recording's fixtures give a runner, so it runs
    # in a launch of its own. Its screenshots and video join the others under a `calendar-` name.
    let calendar = $out | path join calendar
    run-suite $app $calendar --record=$record --recording {|out, cli|
        launcher-stage $out
        calendar-stage $out
    }
    for file in (glob ($calendar | path join '*.{png,mp4}')) {
        let name = $file | path basename
        let name = if ($name | str starts-with calendar-) { $name } else { $'calendar-($name)' }
        cp $file ($out | path join $name)
    }
    print 'e2e: Quick Look, Calculator, Settings and list keys, Bluetooth, Open with…, confirmed Trash, CLI picker, Snapshot controls, Script Commands, the Audio example and joining a calendar meeting passed'
}

def main [] {
    print 'usage: scripts/e2e.nu run <Dupin.app> [--out <dir>] [--record]'
}
