# Agent instructions

- Follow [docs/development.md](./docs/development.md) for building, testing, formatting and changing Dupin.
- When creating an issue or pull request, follow the templates in `.github/ISSUE_TEMPLATE/` or `.github/PULL_REQUEST_TEMPLATE.md`.
- Before you start any change, including one you were asked to make, check it against [docs/philosophy.md](./docs/philosophy.md). If it conflicts, say how and propose something that fits; do not build the conflicting version.
- Don't add click, hover or other pointer-only interactions to the panel. Every action is reached from the keyboard; a new one goes in a row's actions (<kbd>⌘K</kbd>).
- Before opening a pull request that could change the app, verify the change on a Testbox and put a video of it in the body, with the [verify-on-testbox skill](./.agents/skills/verify-on-testbox/SKILL.md). Don't open it without that.
- Don't write comments, doc comments included; the lint rejects them ([Comments](./docs/development.md#comments)).
- Don't add unnecessary tests. E2E beats every other test: extend it first, and write a unit test only for what it can't cover.
- Start every pull request, comment, review and reply you write on GitHub for someone with this note, naming the model that wrote it and the person you act for. Write `opened this` for a pull request and `responding` for anything else. Leave it out only when the person gives you the exact text to post.

  ```md
  > [!NOTE]
  > 🤖 **<model> opened this on behalf of [@<login>](https://github.com/<login>)**
  ```
