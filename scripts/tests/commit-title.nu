use std/assert
use ../commit-title.nu [subject problem]

def main [] {

    # The shapes main's history uses.
    assert equal (problem 'feat(search): keep the panel empty before typing') null
    assert equal (problem 'docs: link Shougoism where Dupin credits it') null
    assert equal (problem 'fix(e2e-tests)!: drop the old recorder') null
    assert equal (problem 'build(deps): bump Rune to dacf5d89') null

    # Anything else names what to change.
    assert ((problem 'Add `pullfrog.yml` workflow') != null)
    assert ((problem 'feat:missing space') != null)
    assert ((problem 'feat: ') != null)
    assert ((problem 'feat:  double space') != null)
    assert ((problem 'feature(search): unknown type') != null)
    assert ((problem 'Feat(search): uppercase type') != null)
    assert ((problem 'feat(): empty scope') != null)
    assert ((problem 'feat(Search): uppercase scope') != null)
    assert ((problem 'feat(search, panel): two scopes') != null)

    # Git's comments and leading blank lines are not the subject.
    assert equal (
        "\n# Please enter the commit message\nfix: keep the first line\n\nbody"
        | subject
    ) 'fix: keep the first line'
    assert equal ("# only comments\n" | subject) ''
    assert ((problem ("# only comments\n" | subject)) != null)
}
