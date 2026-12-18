# Changelog

## 1.0.4

- Fixed in-app updater signatures so older installations (`v1.0.2` and earlier) can update automatically in one click.

## 1.0.3

- Hardened permissions on the shared state folder and uninstaller cleanup so other accounts and sandboxed apps cannot tamper with Yelloud.
- Hardened the audio engine and equalizer against extreme or malformed inputs, concurrent COM resets, and shared-memory races.
- Enabled a strict Content Security Policy in the desktop window, throttled background repair requests, and added DLL search-order protection to the helper.
- Fixed a rare timing issue when muting right after moving the volume slider.
- Restores Windows' Protected Audio setting automatically if the booster ever stands down.

## 1.0.2

- Closing the window no longer ends Yelloud. It goes on next to the clock, and so does the boost. Only "Quit" in the menu of the icon ends it.
- It also no longer ends by itself after a few minutes without a window.

## 1.0.1

- Setup says what it is about to change in Windows, and asks first.
- Uninstalling also removes what Yelloud shared with the audio engine. "Delete the application data" now also deletes your settings.
- Every file says in its properties that it belongs to Yelloud.

## 1.0.0

The first version of Yelloud.

- Turn everything on your PC up to 500%. A limiter keeps loud parts from clipping.
- Give every program a volume of its own.
- Five kinds of sound for what you are listening to, and a night mode.
- Evens out the sound of your headphones, from 8,850 measurements.
- An equalizer you draw.
- Shows how much your ears got this week, and can turn headphones down in time.
- Volume control on the icon next to the clock: scroll, click or middle-click.
- Updates itself when you say so.
