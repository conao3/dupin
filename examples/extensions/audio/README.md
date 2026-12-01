# Audio

Lists your Mac's sound outputs and inputs, makes one the default, and changes an output's volume or mute.

| Keyword   | `audio`                                                                               |
| --------- | ------------------------------------------------------------------------------------- |
| Command   | `audio`                                                                               |
| Installed | No: an example; [install it](../../../docs/features/extensions.md#example-extensions) |
| User docs | This README                                                                           |

## Using it

`audio` and <kbd>Space</kbd> lists every output, then every input, that macOS lets be the default, as Sound settings does. The default of each is tagged **Default**, and an output shows its volume, or **Muted**. Typing a name or a transport, such as `bluetooth` or `airplay`, finds a device. A Mac that lists no sound devices, such as a virtual machine, shows one row saying so.

| Key           | Does                                                                                                                                                                                                                   |
| ------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| <kbd>↩</kbd>  | **Use for Output** or **Use for Input**: makes the device the default.                                                                                                                                                 |
| <kbd>⌘K</kbd> | On an output: **Mute** or **Unmute**, and **Volume Up** and **Volume Down**, which move it to the next tenth at least half a tenth away, from 19% to 30% or 10%, so a device that rounds to its own steps still moves. |

An output without a volume or mute macOS can set, as a display over HDMI or DisplayPort often is, offers only **Use for Output**. Raising the volume of a muted output leaves it muted, as the toast says.

## How it's built

The example of the `audio` capability.

- **`items()`**: reads `audio.devices()` once and answers with an Output and an Input section and a `ttl` of 2 seconds, so Dupin refreshes the list in the background only while its keyword shows it, and a device you plug in appears without a keystroke. Typing never waits on CoreAudio, and the main search never runs it.
- **Actions:** **Use for Output** and **Use for Input** call `audio.setDefault`; **Mute** and **Unmute** call `audio.setMuted`; **Volume Up** and **Volume Down** read the output's volume again, so a stale row can't jump it, and call `audio.setVolume`, asking for the next tenth again, up to three times, while a device with coarser steps rounds back to where it was. Each calls `items.invalidate()` and says what changed, or that the device is no longer connected when the service answers `not-found`.
- **Capabilities:** `audio`:

  | Scope           | Why                                                                       |
  | --------------- | ------------------------------------------------------------------------- |
  | `audio:read`    | The list. It may run while you type.                                      |
  | `audio:control` | Choosing the default, the volume and mute; only from an action you chose. |

  Neither needs macOS access.

## Files

| Path              | What                                                                                                                                                                    |
| ----------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `package.json`    | The manifest.                                                                                                                                                           |
| `main.ts`         | `items`, the volume steps and the actions.                                                                                                                              |
| `fixtures/*.json` | The list, choosing a default, volume and mute, a device that rounds its volume, one too coarse to move, a Mac with no devices, waiting for consent, and a denied scope. |

## Test it

```sh
dupin ext test examples/extensions/audio
dupin ext render examples/extensions/audio examples/extensions/audio/fixtures/list.json list.png --step 1
```

Each fixture answers `audio` from `replies.audio`, a fixed set of devices that the steps' choices change, so nothing on your Mac changes.
