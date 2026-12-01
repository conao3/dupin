# Settings

Settings is Dupin's preferences window; the panel also finds macOS settings panes alongside apps.

## Open it

Press <kbd>⌘,</kbd> in the panel, or type `dupin settings` and press <kbd>↩</kbd>. See [Keys](../usage.md#keys).

## What you see

- A sidebar of pages: General, Search, Keywords, Snippets, Snapshots, Appearance, Permissions, Sync, Updates and more.
- **Search settings** sits at the top of the sidebar.
- At the foot of the sidebar: **Show Welcome** and **Acknowledgements**.
- At the foot of General, **Advanced** shows the rows you rarely change: System Command Automation, the anonymous usage ping, Relaunch and Configuration.
- Rows a read-only `config.toml` sets are locked and marked **Managed by Nix** or **Set in config.toml**.

<picture>
<source media="(prefers-color-scheme: dark)" srcset="../images/settings/general-dark.png" />
<img alt="Settings → General: hotkey, selection hotkey, display, position, rows, input source and launch at login, with Advanced collapsed below them and the pages in the sidebar." src="../images/settings/general-light.png" width="760" />
</picture>

<picture>
<source media="(prefers-color-scheme: dark)" srcset="../images/settings/search-dark.png" />
<img alt="Settings → Search: switches for the calculator, currency conversion, recent items, calendar search, clipboard history and snippet pasting." src="../images/settings/search-light.png" width="760" />
</picture>

## What you can do

| Key / action                                                   | What it does                                                                                                                                                                                   |
| -------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| <kbd>⌘,</kbd> in the panel                                     | Opens Settings                                                                                                                                                                                 |
| Type a pane's name, such as `bluetooth`, then <kbd>↩</kbd>     | Opens that pane in System Settings                                                                                                                                                             |
| **Search settings** / <kbd>⌘F</kbd>                            | Focuses **Search settings**. On Snapshots and Extensions, <kbd>⌘F</kbd> focuses that page's own search when it is available; <kbd>Tab</kbd> or click to reach the sidebar field.               |
| <kbd>↑</kbd> / <kbd>↓</kbd>, <kbd>Return</kbd>, <kbd>Esc</kbd> | In settings search: select a result, jump to it, or clear the query.                                                                                                                           |
| Settings → Keywords                                            | Lists every keyword, records the [shortcut](./keywords.md#shortcuts) that opens each command, and edits your [aliases](./keywords.md#aliases) and the Dictionary and snippet keywords          |
| Settings → Snippets                                            | Lists every [snippet](./snippets.md#adding-and-editing), adds, edits and deletes the ones stored in Dupin, and shows `config.toml`'s read-only                                                 |
| **Rows**                                                       | Sets how many result rows the panel shows before its list scrolls, or **Auto**; **Use N** picks the count recommended for the display the panel opens on. See [Rows](../configuration.md#rows) |
| General → **Up key / Down key**                                | Records a chord that works as <kbd>↑</kbd> or <kbd>↓</kbd> in the lists; see [Up and down keys](../configuration.md#up-and-down-keys)                                                          |
| **Launch at login**                                            | Starts Dupin at login; see [Launch at login](#launch-at-login)                                                                                                                                 |
| **Anonymous usage ping**                                       | Turns off the one anonymous ping a day an official release sends; **Details** opens [Telemetry](./telemetry.md)                                                                                |
| **Relaunch**                                                   | Restarts Dupin, installing a staged update first                                                                                                                                               |
| General → Advanced → Configuration → **Open file**             | Opens config.toml in its default editor                                                                                                                                                        |
| General → Advanced → Configuration → **Open folder**           | Shows the folder that holds it, with `extensions/` and `shaders/`, in Finder, creating it first if it doesn't exist                                                                            |
| **Show Welcome**                                               | Brings back the [first-run](#first-run) welcome                                                                                                                                                |
| **Acknowledgements**                                           | Opens the licences and copyright notices of the open-source code and data Dupin includes                                                                                                       |

## Notes

- Settings saves to `config.toml` when it is writable. With a read-only file, other edits are saved in Dupin's [encrypted storage](./storage.md); see [Configuration](../configuration.md) for paths and precedence.
- Search settings matches names and related terms across pages without changing their values. Personal snippet text and Sync passphrases are not searchable.
- Searching for a macOS settings pane in the launcher does not open it until you choose it.

<details>
<summary>macOS settings panes</summary>

Dupin discovers panes that the installed macOS declares as settings extensions and explicitly allows opening through its settings URL scheme; availability and names follow that macOS version. Searching does not open or change settings.

`dupin settings` uses the same window handoff as <kbd>⌘,</kbd>.

</details>

<details>
<summary>Locked rows</summary>

Settings saves to `config.toml` when it is writable. With a read-only file, the keys it sets are locked: rows show **Managed by Nix** when the file links into the Nix store, and **Set in config.toml** otherwise. Other edits are saved in Dupin's [encrypted storage](./storage.md).

</details>

<details>
<summary>Acknowledgements</summary>

Dupin.app carries the notices as `Contents/Resources/ThirdPartyNotices.txt`; `dupin --licenses` prints the same text.

</details>

## First run

The first launch opens Settings with a short welcome: choose the hotkey, turn on launch at login, see what the [anonymous usage ping](./telemetry.md) sends and turn it off if you like, and see which keys switch modes.

> [!TIP]
> <kbd>⌘Space</kbd> is Spotlight's shortcut too. To give it to Dupin, turn off Show Spotlight search in System Settings → Keyboard → Keyboard Shortcuts → Spotlight, or choose another hotkey. When another app holds the chord you press, Dupin names it.

<details>
<summary>When the welcome appears</summary>

The welcome appears once. It is skipped for anyone who used Dupin before: when its usage history exists in [encrypted storage](./storage.md#built-in-namespaces), or an older `history.json` in `~/Library/Application Support/Dupin` that Dupin has yet to move there. Its last step mentions [Settings → Sync](./sync.md) without asking anything about it. **Show Welcome** in the Settings sidebar brings it back.

</details>

## Launch at login

In Settings → General, turn **Launch at login** on or off. If macOS requires approval, choose **Open Login Items** and allow Dupin in System Settings; Dupin refreshes the status when you return.

Choose **Relaunch** in Settings → General → Advanced to restart Dupin. If an update is already staged, relaunch installs it first.

> [!NOTE]
> This setting is managed by macOS and is available in the signed app bundle outside the Nix store. With Nix, use `launchd.enable`; see [Configuration › Nix](../configuration.md#nix).
