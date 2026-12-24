# Leviosa Software

[![Listed on Rustyard](https://rustyard.store/badge.svg)](https://rustyard.store/apps/leviosa-software/)

A small Windows app that does one thing: control your microphone. Written in Rust.

It was made for the Fantech Leviosa, whose touch mute button can be unreliable on some PCs, so muting happens in Windows instead. It works with any other microphone too: if no Leviosa is plugged in, it controls your default one.

![Leviosa Software in light mode](docs/light.png)

![Leviosa Software in dark mode](docs/dark.png)

## Features

- **Your own shortcut:** any key or combination, as toggle, push to talk or hold to mute
- **More shortcuts:** separate keys for mute, unmute, push to talk and volume, including mouse buttons, with a release delay
- **Per-app profiles:** for example push to talk whenever a game is running
- **Stream Deck and scripts:** run it with `--toggle`, `--mute`, `--unmute` or `--quit`
- **You can see you're muted:** a muted-mic badge stays above other windows, with your choice of look, shape and color, and a sound of your choice
- **English and Arabic**, with a right-to-left layout
- **Sound:** mic volume, lock it so games can't change it, pick input and output
- **Test:** hear yourself, or record 5 seconds and play it back
- **Updates in one click:** it checks GitHub once a day and tells you about a new version; the installed app downloads it, verifies it and installs it when you say so
- **Stays muted:** unplugging the mic, switching microphones or waking the PC does not put you live
- **Stays out of the way:** lives next to the clock and can start with Windows
- Light, dark and system themes; Mica, Mica Alt, Acrylic or solid window; your Windows accent color or one of seven others
- A compact always-on-top window when you only need the button and the level

## Install

1. Download **Leviosa-Software-Setup.exe** from the [latest release](https://github.com/i1Zeus/leviosa-software/releases/latest).
2. Run it. It installs for your account only and needs no administrator rights.

The exe is not code-signed, so Windows SmartScreen may warn you. Choose **More info**, then **Run anyway**. Releases are built by GitHub Actions from the tagged source. You can check a download with `gh attestation verify Leviosa-Software-Setup.exe --repo i1Zeus/leviosa-software`.

Prefer not to install? Download **Leviosa-Software-portable.exe** and run it.

**Requirements:** Windows 10 or 11, 64-bit, with the [WebView2 runtime](https://developer.microsoft.com/microsoft-edge/webview2/) (already part of Windows 11).

## Use

The default shortcut is **Ctrl + Alt + F12**. Change it under **Shortcut**.

Settings are saved in `%APPDATA%\LeviosaSoftware`. Once a day the app asks GitHub whether there is a newer version, and it downloads that version only when you choose to install it. These requests send nothing about you beyond what any web request does, and you can turn the daily check off under **Settings**. It makes no other network requests of its own.

The app mutes the microphone in Windows. It cannot change the light on the microphone itself.

## Uninstall

Windows **Settings > Apps > Installed apps > Leviosa Software > Uninstall**.

## Build from source

With [Rust](https://rustup.rs) (MSVC toolchain) installed:

```powershell
.\build.ps1
```

The setup and portable exe files end up in `dist`.

## Credits

- Fonts: [Rubik](https://github.com/googlefonts/rubik) and [Cairo](https://github.com/Gue3bara/Cairo), under the SIL Open Font License ([licences](src/fonts))

The look is inspired by the [Arke](https://github.com/Koimsurai/Arke) file manager. No Arke code or assets are used.

This is an independent project, not affiliated with or endorsed by Fantech.

## License

[MIT](LICENSE)
