# An agent uses a screen

For programs that only have a window. An agent sees the screen of one of your computers, clicks and types there, also from [another computer](computers.md). This is off until you turn it on.

## Start

1. At the computer with the program, turn on **My agents may use this computer** in the app under **Access**, or run `zack screen on`. The first time, this downloads [cua-driver](https://github.com/trycua/cua), the program that sees the screen. A Mac then asks for two switches, both for **CuaDriver**, and once more before its first picture: press **Allow**.
2. For an agent on another computer, also run `zack computer agents on` there.
3. Tell the agent what to do. A card shows which agent asks and for which job. Choose **Look only** or **Look and act**, for 1 hour or 8 hours.

<p>
<picture>
  <source media="(max-width: 600px) and (prefers-color-scheme: dark)" srcset="media/screen-phone-dark.webp">
  <source media="(max-width: 600px)" srcset="media/screen-phone-light.webp">
  <source media="(prefers-color-scheme: dark)" srcset="media/screen-dark.webp">
  <img src="media/screen-light.webp" alt="A card. Claude Code on studio wants to use the screen of web-2: open the invoice from the printer shop in the mail program and save it under Taxes 2026. It sees everything that is open there. The buttons say 1 hour, 8 hours, Look only, Look and act, No." width="100%">
</picture>
</p>

The agent sees everything that is open on that screen, and its pictures usually go to the maker of its model. Close what is private first.

## Stop

Press Escape twice at that computer, or press **Stop** in the app or on your server. It also ends when the time is over or the connection breaks. What the agent opened stays open.

While an agent acts on a computer, Zack takes no approval or answer from there, because the agent could click it. It takes none from Slack either, which does not say where you pressed. Open your Zack server in the browser of your phone, or use another computer. It has to be signed in since before the agent began.

## What works where

| | |
| --- | --- |
| Windows | Not in programs that run as administrator |
| macOS | After the two switches, Accessibility and Screen Recording, and **Allow** for the first picture |
| Linux with X11 | Yes |
| Linux with Wayland | Only some programs. Escape may not reach Zack there, **Stop** does |

Pictures and typed words are not stored by Zack. Both computers note who asked, looked, acted and stopped, and when.

[What can go wrong, and what answers it](SCREENS.md)
