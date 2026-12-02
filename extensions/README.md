# Bundled extensions

Each folder here is an extension package that ships inside Dupin.app. They run in the same sandboxed extension host, under the same limits, as any package you install. [Bundled extensions](../docs/features/extensions.md#bundled-extensions) covers how they ship, their grants and how to override one, and [the bundling rule](../docs/design/extension-platform.md#built-ins-as-bundled-extensions) decides what belongs here. Packages that don't ship, to install or copy, are in [`examples/extensions`](../examples/extensions).

| Package                                   | Keyword               | On by default              | What it does                                                          |
| ----------------------------------------- | --------------------- | -------------------------- | --------------------------------------------------------------------- |
| [calculator](./calculator/)               | None: the main search | Yes (`calculator`)         | Answers calculations and unit and currency conversions.               |
| [calendar](./calendar/)                   | `cal`                 | No (`[calendar] enabled`)  | Lists and searches calendar events.                                   |
| [clipboard-history](./clipboard-history/) | `clip`                | No (`[clipboard] enabled`) | Keeps what you copy and copies or pastes it again.                    |
| [contacts](./contacts/)                   | `contact`             | No                         | Lists your contacts and writes to or calls one.                       |
| [dictionary](./dictionary/)               | `define`, `d`         | Yes                        | Looks words up in Dictionary.app's dictionaries.                      |
| [dupin](./dupin/)                         | `help`                | Yes                        | Links to Dupin's documentation, issues, source and website.           |
| [emoji](./emoji/)                         | `emoji`               | Yes                        | Picks an emoji or symbol by its English or Japanese name.             |
| [running-apps](./running-apps/)           | `quit`                | No                         | Hides, quits and force quits running apps, from its list or app rows. |
| [snippets](./snippets/)                   | `snip`                | Yes                        | Copies or pastes saved text, and adds and edits stored snippets.      |
| [web-search](./web-search/)               | `web`, and each alias | Yes                        | Lists the web searches the main search reaches by alias.              |

A package that is off by default waits for its switch in Settings → Extensions. A setting in brackets is a former built-in's own switch, which must be on too; calculator, calendar, clipboard-history, dictionary, snippets and web-search are ports of former built-ins.

## Where to start

| To learn                                               | Read                                                                                                                       |
| ------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------- |
| `search(query)` and nothing else                       | [dupin](./dupin/), then [dictionary](./dictionary/) for a host service and a detail pane.                                  |
| `search` with sections and `emptyQuery`                | [calendar](./calendar/).                                                                                                   |
| An `items()` catalogue, sent in parts                  | [emoji](./emoji/).                                                                                                         |
| Web search items and config.toml preferences           | [web-search](./web-search/).                                                                                               |
| The main search (`defaultSearch`) and `run` actions    | [window-management](../examples/extensions/window-management/), an example.                                                |
| Pushed views and forms                                 | [snippets](./snippets/) for a form, the [proc](../examples/extensions/proc/) example for a detail page.                    |
| A view pushed from a `run` action, with sections       | [contacts](./contacts/).                                                                                                   |
| `events.clipboard`, `storage` and `items.invalidate()` | [clipboard-history](./clipboard-history/).                                                                                 |
| `exec` profiles and a catalogue with a `ttl`           | The [port](../examples/extensions/port/) example is the smallest; [proc](../examples/extensions/proc/) adds more profiles. |
| `files` scopes, declared preferences and stored state  | The [repo](../examples/extensions/repo/) example.                                                                          |
| Kind actions composed by default (`dupin.provides`)    | [running-apps](./running-apps/); see [Advanced composition](../docs/features/advanced.md#extensions).                      |
| npm packages, bundled with `dupin ext new --bundle`    | The [change-case](../examples/extensions/change-case/) example.                                                            |

[`examples/extensions`](../examples/extensions) holds the packages that don't ship: Processes, Ports, Repositories and Window Management, which used to be bundled, Audio, a smaller word counter and notes list, a reminders list that completes one from `run` actions, and change-case, which bundles an npm package. `cargo test -p dupin every_example_with_fixtures_passes_them` replays the fixtures of each one that has them.

## Extension docs

- [Manifest](../docs/features/extension-manifest.md): the `dupin` key of `package.json`.
- [API](../docs/features/extension-api.md): `search`, `items`, actions, views, forms and events.
- [Capabilities](../docs/features/extension-permissions.md): what a package may ask to use.
- [Developing and testing](../docs/features/extension-testing.md): `dupin ext` and fixtures.
- [Distributing](../docs/features/extension-distribution.md): building, sharing and installing.
- [Built-ins as bundled extensions](../docs/design/extension-platform.md#built-ins-as-bundled-extensions): why each former built-in became a package.

## Working on them

Every package is TypeScript that Dupin runs as written, typed by [`sdk/dupin.d.ts`](../sdk/dupin.d.ts). In `nix develop`:

```sh
tsc --project extensions/tsconfig.json     # type-check every package and the TypeScript examples
cargo run -p dupin -- ext test extensions/calendar
cargo run -p dupin -- ext render extensions/calendar extensions/calendar/fixtures/upcoming.json upcoming.png
```

Run `dupin` from this checkout's build, as above, so a package here replays as the bundled package it is; the READMEs write it as plain `dupin`. `cargo test -p dupin every_bundled_extension_passes_its_fixtures` replays every package's fixtures, and the `extensions::overrides` test fails for a package added here without a case of its own. That test also fails when a package that ports a built-in declares a `keyword` the built-in doesn't answer by default, or any keyword when the built-in answers only the main search, as Calculator does. Other tests fail when a bundled `package.json` holds a top-level key besides `name`, `version`, `private` and `dupin`.

The build seals each package folder by a hash of every file in it, its README and fixtures included, and ships the folder whole; a folder that no longer matches stays off, so rebuild after editing one. A package's revision, which its grants follow, hashes only `package.json` and its modules.
