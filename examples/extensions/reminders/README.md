# Reminders

Lists the reminders you haven't completed, overdue and due today first, and completes the one you choose.

| Keyword   | `rem`                                                                             |
| --------- | --------------------------------------------------------------------------------- |
| Command   | `reminders`                                                                       |
| Installed | No: an example; install it with `dupin ext install examples/extensions/reminders` |
| API docs  | [Reminders](../../../docs/features/extension-permissions.md#reminders)            |

## How it's built

- **`search(query)`** with `emptyQuery`: reads the reminders not yet completed, at most 50, whose title or list holds every word typed, and lists them under **Overdue**, **Today**, **Upcoming** and **No Due Date**. A reminder due on a day is overdue once that day is over; one due at a time, once the time has passed. Each row shows when it is due, as `labels` writes it in the Mac's locale, its list, and its priority as a tag. On `needs-consent` it lists nothing, since Dupin shows the request to allow, or for macOS access, above the results.
- **Actions:** **Complete** (<kbd>↩</kbd>) runs `actions.complete`, which marks the reminder completed and returns `refresh` with a toast, so the list is read again without it. <kbd>⌘K</kbd> also offers **Open in Reminders**, the reminder's `link`, and **Copy Title**. Every action is reached from the keyboard.
- **Capabilities:** `reminders: { access: ["read", "complete"] }`. Reading runs while you type; completing needs the action you chose. Both need macOS Reminders access, which Dupin asks for only from **Request Access**. It declares no `completedDays`, so it never sees completed reminders. Creating reminders is out of scope.

## Files

| Path              | What                                                                                    |
| ----------------- | --------------------------------------------------------------------------------------- |
| `package.json`    | The manifest.                                                                           |
| `main.ts`         | The sections, the rows and `complete`.                                                  |
| `fixtures/*.json` | Listing and narrowing, completing one and the actions under <kbd>⌘K</kbd>, and consent. |

## Test it

```sh
dupin ext test examples/extensions/reminders
dupin ext render examples/extensions/reminders examples/extensions/reminders/fixtures/list.json list.png
```

Each fixture gives the reminders in `replies.reminders`, in the reminders service's shape, with their labels written as an en-GB Mac in UTC would. Completing one marks it completed at the fixture's `now`, so the step after it lists the rest.
