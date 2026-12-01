# Contacts

Lists your contacts, and writes to, calls or FaceTimes one from its page.

| Keyword       | `contact`                                   |
| ------------- | ------------------------------------------- |
| Command       | `contacts`                                  |
| On by default | No: turn it on in Settings → Extensions     |
| User docs     | [Contacts](../../docs/features/contacts.md) |

## How it's built

- **`items()`**: `contacts.list()` as one row per contact. A part takes reads until it holds 500 rows or 224 KiB of row text; the first part is a list and each further one an `update` that appends to it, with the next page's `after` and `offset` and the counts so far in `cursor`, and a `ttl` of 300 seconds. Before Dupin's limits for one catalogue (10,000 rows, 8 MiB, 29 parts), it stops and adds a row saying only the first ones are listed. Each row's `id` is the contact's, its subtitle the organisation, first address and first number, and its `matchText` the organisation, every address and number and each number's digits, which `"match": "words"` finds it by. On `needs-consent` or `os-denied` it returns no rows, and Dupin lists the request, or where macOS's refusal is changed, above them; once macOS answers, Dupin reads the list again.
- **Actions:** **Show Addresses and Numbers** (<kbd>↩</kbd>), a `run` action whose handler returns a `push` effect titled with the contact's name, and **Copy Name**.
- **`views.contact`**: `contacts.get()` with the pushed `id`, as **Email**, **Phone** and **Contacts** sections. An address's row has its `mailto:` link as `url` and the address as `text`; a number's has its `tel:` link, the number and a **FaceTime** `open` action; **Open in Contacts** has the contact's `link`. Typing narrows the rows by title or label.
- **Capabilities:** `contacts: ["read"]`, which needs macOS Contacts access and no activation. The links come from the view's own read, the only call that may open them, which is why the catalogue's rows push a view rather than open anything themselves.

## Files

| Path              | What                                                     |
| ----------------- | -------------------------------------------------------- |
| `package.json`    | The manifest and its capability.                         |
| `main.ts`         | `items`, the actions and the contact's view.             |
| `fixtures/*.json` | The list, a contact's page, and the request for consent. |

## Test it

```sh
dupin ext test extensions/contacts
dupin ext render extensions/contacts extensions/contacts/fixtures/list.json list.png
```

Each fixture lists the cards a read sees in `replies.contacts`, so nothing on the Mac is read. Run `dupin` from this checkout's build; see [Working on them](../README.md#working-on-them).
