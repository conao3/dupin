---
name: verify-on-testbox
description: Run a change on a Blacksmith Testbox and record a video of it for the pull request body. Use before opening any pull request that could change the app.
---

# Verify on Testbox

1. Make the E2E scenario in `scripts/e2e/` exercise the change, so that the recording shows it. Don't add a unit test for what E2E already shows.
2. Commit and push the branch.
3. From the worktree root, in the development shell, warm up a box. `origin` must name `dupinapp/dupin`.

   ```sh
   blacksmith --org dupinapp testbox warmup .github/workflows/testbox-dev.yml \
     --ref <pushed-branch> --job dev --idle-timeout 30
   ```

4. Build and record. Run everything through the job's tmux server, which has Nix and the grants:

   ```sh
   tmux='~/.nix-profile/bin/tmux -S /tmp/testbox.sock run-shell -c $PWD'
   blacksmith --org dupinapp testbox run --id <id> --wait-timeout 40m \
     "$tmux 'nix develop --command just build'"
   blacksmith --org dupinapp testbox run --id <id> \
     "$tmux 'just e2e result/Applications/Dupin.app --record'"
   blacksmith --org dupinapp testbox download --id <id> target/e2e/launcher-flow.mp4
   ```

5. Stop the box: `blacksmith --org dupinapp testbox stop --id <id>`.
6. Watch the video. It must show the change working and nothing private.
7. Attach it with `gh pr create --attach`, and say in the body where it was recorded and what it shows.

If a fix is needed, push it and record again.

## Boundaries

- Don't open the pull request without the video. A change with nothing to see has no video; put the Testbox command and its result in the body instead.
- If Testbox is unavailable, a local recording is the last resort; say why in the body.
- Never run the E2E suite on a Mac in use: its snapshots and video hold whatever the panel lists. Record a headless `--realtime` run on fixtures instead.
- Check which files the first run will sync; untracked files are sent too.
