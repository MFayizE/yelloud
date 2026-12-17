<p align="center">
  <img src="docs/banner.png" alt="Yelloud: turn Windows up past 100%" width="100%">
</p>

<p align="center">
  <b>Yelloud makes Windows louder.</b><br>
  Boost everything up to 500%, give each app its own volume, and tune the sound for your headphones,<br>
  all from a small icon next to the clock. Free and open source.
</p>

<p align="center">
  <a href="https://github.com/MFayizE/yelloud/releases/latest/download/Yelloud-Setup-x64.exe"><b>Download for Windows</b></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/MFayizE/yelloud/releases/latest/download/Yelloud-Setup-arm64.exe">ARM version</a>
  &nbsp;·&nbsp;
  <a href="https://mfayize.github.io/yelloud/">Website</a>
  &nbsp;·&nbsp;
  <a href="https://github.com/MFayizE/yelloud/releases">What's new</a>
  &nbsp;·&nbsp;
  <a href="https://github.com/MFayizE/yelloud/issues">Report a problem</a>
</p>

## What it does

<table>
  <tr>
    <td width="33%" valign="top">
      <picture><source media="(prefers-color-scheme: dark)" srcset="docs/level-dark.webp"><img src="docs/level-light.webp" alt="The level page, set to 240%"></picture>
      <p><b>Louder than 100%</b><br>Up to 500% for everything you hear. A limiter holds back the peaks, so loud parts don't clip.</p>
    </td>
    <td width="33%" valign="top">
      <picture><source media="(prefers-color-scheme: dark)" srcset="docs/apps-dark.webp"><img src="docs/apps-light.webp" alt="The apps page with a level for each program"></picture>
      <p><b>A volume for every app</b><br>Turn up a quiet video and keep the voice chat low, at the same time.</p>
    </td>
    <td width="33%" valign="top">
      <picture><source media="(prefers-color-scheme: dark)" srcset="docs/tone-dark.webp"><img src="docs/tone-light.webp" alt="The tone page with five kinds of sound"></picture>
      <p><b>Sound that fits</b><br>For small speakers, films or speech. Night mode softens loud scenes.</p>
    </td>
  </tr>
  <tr>
    <td valign="top">
      <picture><source media="(prefers-color-scheme: dark)" srcset="docs/headphones-dark.webp"><img src="docs/headphones-light.webp" alt="Searching for a headphone model"></picture>
      <p><b>Tuned for your headphones</b><br>Pick your model, and its coloring is evened out. 8,850 measurements are built in.</p>
    </td>
    <td valign="top">
      <picture><source media="(prefers-color-scheme: dark)" srcset="docs/equalizer-dark.webp"><img src="docs/equalizer-light.webp" alt="Drawing an equalizer curve"></picture>
      <p><b>An equalizer you draw</b><br>Drag a line, keep the curves you like, and hold a button to compare.</p>
    </td>
    <td valign="top">
      <picture><source media="(prefers-color-scheme: dark)" srcset="docs/settings-dark.webp"><img src="docs/settings-light.webp" alt="Settings with the weekly listening estimate"></picture>
      <p><b>Kind to your ears</b><br>Estimates how much they got this week, and can turn headphones down in time.</p>
    </td>
  </tr>
</table>

Every speaker and headphone keeps its own settings, and Yelloud switches along with Windows.

## Install

1. [Download Yelloud](https://github.com/MFayizE/yelloud/releases/latest/download/Yelloud-Setup-x64.exe) and open it. It needs Windows 10 or 11.
2. Windows may say that it protected your PC, because Yelloud is [not signed yet](docs/code-signing-policy.md). Choose **More info**, then **Run anyway**.
3. Allow the changes. Sound stops for a few seconds while your devices are set up.

New versions show up in the app. One click installs them.

## Use it without opening it

| Do this | and you get |
| --- | --- |
| Scroll on the icon next to the clock | louder, quieter |
| Click it | small volume control |
| Middle-click it | mute |
| Right-click it | everything else |
| <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>↑</kbd> or <kbd>↓</kbd> in any program | louder, quieter |
| <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>B</kbd> in any program | pause, to compare |

No icon there? Drag it out of the <kbd>^</kbd> menu.

## Good to know

- **How much louder it gets depends on the recording.** Quiet ones gain the most. Loud ones are already close to the limit.
- **Loud sound can damage your hearing.** Start low, above all with headphones.
- **Some programs get past it.** Those that use a device exclusively, such as some music players and recording software, are not boosted.
- **The ARM version** has not been tried on a real ARM PC yet.

## What it changes on your PC

Yelloud adds an audio effect to your playback devices, the way manufacturers do. There is no virtual sound card, and nothing is put into other programs. A small background service repairs the setup after driver and Windows updates.

Windows normally only loads effects certified by Microsoft. Setup turns that rule off (`DisableProtectedAudioDG`), which can keep some copy-protected content from playing. Uninstalling puts this and every device back the way it was.

Yelloud collects nothing. It only contacts GitHub, when it starts and then once a day, to look for a new version. You can turn that off. More in the [privacy policy](docs/privacy.md).

## Build it yourself

You need [Rust](https://rustup.rs), [Node.js 22](https://nodejs.org) and the [C++ build tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/).

```sh
git clone https://github.com/MFayizE/yelloud
cd yelloud/ui
npm ci
npx tauri build
```

The installer ends up in `target/release/bundle/nsis`. With `npm run dev`, the windows also open in a browser, without touching your sound.

| Folder | |
| --- | --- |
| `crates/yelloud-dsp` | what happens to the sound |
| `crates/yelloud-apo` | the effect Windows loads |
| `crates/yelloud-helper` | setup, repair and removal |
| `ui` | the app |

## License

[Code signing policy](docs/code-signing-policy.md) · [Privacy policy](docs/privacy.md)


[GPL-3.0-or-later](LICENSE). You may use, study, change and share Yelloud. Versions you share must stay open too.

Headphone measurements come from [AutoEq](https://github.com/jaakkopasanen/AutoEq) (MIT). The fonts are [Manrope](https://github.com/sharanda/manrope) and [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) (OFL).
