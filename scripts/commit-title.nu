#!/usr/bin/env nu

# Holds commit subjects and pull request titles to Conventional Commits: the commit-msg hook
# checks each commit, and CI the pull request title, which becomes the squash commit on main.
# See docs/development.md, "Commits and pull requests".

const TYPES = [
    build
    chore
    ci
    docs
    feat
    fix
    perf
    refactor
    revert
    style
    test
]

# Subjects Git writes itself, for a merge, a revert, a reapply or an autosquash.
const GIT_PREFIXES = [
    'Merge '
    'Revert "'
    'Reapply "'
    'fixup! '
    'squash! '
    'amend! '
]

def main []: nothing -> nothing {
    help main
}

# Check the subject of the commit message in `file`, as the commit-msg hook.
def "main message" [file: path]: nothing -> nothing {
    let subject = open --raw $file | subject
    if ($GIT_PREFIXES | any {|prefix| $subject | str starts-with $prefix }) {
        return
    }
    check 'commit subject' $subject
}

# Check a pull request title.
def "main title" [title: string]: nothing -> nothing {
    check 'pull request title' $title
}

def check [what: string, title: string]: nothing -> nothing {
    let problem = problem $title
    if $problem != null {
        error make --unspanned {
            msg: $"The ($what) \"($title)\" is not a Conventional Commit: ($problem)"
        }
    }
}

# The first line of a commit message that Git keeps: not blank and not a comment.
export def subject []: string -> string {
    lines
    | where {|line| ($line | str trim) != '' and not ($line | str starts-with '#') }
    | get 0?
    | default ''
}

# Why `title` is not `<type>(<scope>): <description>` or `<type>: <description>`, or null.
export def problem [title: string]: nothing -> any {
    let parts = $title | parse --regex '^(?<type>[a-z]+)(?<scope>\([^)]*\))?!?: (?<description>.*)$'
    if ($parts | is-empty) {
        return 'write "<type>(<scope>): <description>" or "<type>: <description>"'
    }
    let parts = $parts | first
    if $parts.type not-in $TYPES {
        return $"\"($parts.type)\" is not one of ($TYPES | str join ', ')"
    }
    if $parts.scope != null and not ($parts.scope =~ '^\([a-z0-9][a-z0-9-]*\)$') {
        return $"the scope \"($parts.scope)\" must be lowercase letters, digits and hyphens"
    }
    if ($parts.description | str trim) == '' or ($parts.description | str starts-with ' ') {
        return 'describe the change after ": "'
    }
    null
}
