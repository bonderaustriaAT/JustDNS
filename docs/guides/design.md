# Theme

*A German version of this guide is in [design.de.md](design.de.md).*

The interface ships four colour worlds. One click and every page looks
different: background, cards, lines, signal colour and shadows change together.
The choice applies to your browser only, not to other users and not to your
other devices.

## Switching

The theme sits where the language sits:

- **On a computer**: click your user at the top right, row **Theme**.
- **On a phone**: tab **More**, in the section with your user name, row
  **Theme**.

Four round swatches show each colour world in the current mode. The active one
has a ring. A click switches at once, with no reload and nothing to save.

## The four colour worlds

| Colour world | Character |
| --- | --- |
| **Horizon** | The default: green signal tone, soft gradient, glass surfaces |
| **Night** | Neutral grey with a blue signal tone, calmer and cooler |
| **Amber** | Warm paper with an amber tone, easy on the eyes at night |
| **Contrast** | Hard lines, no glass, no glow, maximum text contrast |

**Contrast** is meant for screens in bright light and for anyone who finds the
soft surfaces too weak a separation.

## Light and dark

Light or dark stays a separate setting, independent of the colour world. All
four come in both. Switch it with the sun or moon icon in the header, on a phone
with the **Dark theme** or **Light theme** row in the **More** tab. Without a
choice of your own, JustDNS follows the device.

## Where the choice lives

Colour world and light/dark live in the browser's local storage
(`justdns.skin` and `justdns.theme`). They are never sent to the node and are
not part of any backup. Clear the browser data and the interface starts with
**Horizon** again, following the device.
