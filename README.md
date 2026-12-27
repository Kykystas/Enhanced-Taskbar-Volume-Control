# Enhanced Taskbar Volume Control

<img src="assets/volume-scroll-256.png" width="72" alt="Mouse wheel and volume level icon">

A small native Windows app: point at an application's taskbar button and scroll to change **that application's volume**, without opening the mixer or changing the system master volume.

## Download

[Download Enhanced Taskbar Volume Control 0.1.3 (Windows x64)](https://github.com/Kykystas/Enhanced-Taskbar-Volume-Control/raw/refs/heads/main/downloads/Enhanced-Taskbar-Volume-Control-0.1.3-win-x64.zip)

Extract the ZIP to a permanent folder and run `EnhancedTaskbarVolumeControl.exe`. No .NET runtime or administrator rights are needed. The turquoise tray icon may be under the hidden-icons arrow. To start it automatically at sign-in, double-click **Enable-Autostart.bat**. **Disable-Autostart.bat** reverses that change.

Do not run the original or another per-app mouse-wheel volume utility at the same time.

## Controls

- Scroll up/down while hovering over an application's taskbar button.
- Right-click the tray icon: select 1%, 2%, 3%, 5%, 10%, 15% or 20% per notch (5% by default), or exit.
- The on-screen meter updates without taking focus; the app preserves system master volume and mute.

## What makes it different

- Native, lightweight Rust implementation using Win32, UI Automation and Windows Core Audio.
- Cached taskbar and audio-session lookup, with a separate mouse hook.
- Asynchronous per-session writes: fast scrolls accumulate the desired level instead of waiting for each slow Windows volume call. The indicator shows the requested level immediately; the audio service applies it as soon as possible.
- Multiple monitors and active audio output devices supported where the application's identity can be verified.
- A compact custom tray icon; no services, driver installation or network requests by the application.

## Compatibility and limitations

Tested on Windows 11 x64 with two taskbars, Discord, Steam, Spotify and browsers. The tool requires an existing Windows audio session and reliable process/app identification. Unknown or ambiguous shared-host sessions are ignored rather than altering the wrong app. A cold UI Automation lookup, a changed taskbar layout, or a slow audio driver can delay the actual volume change. Windows 10 and other taskbar replacements have not been verified.

The app reads the original utility's volume step when no Rust preference exists. Rust settings are stored separately in `%APPDATA%\TaskbarVolumeControl\settings-rust.json`. Optional local timing diagnostics can be enabled by starting the executable with `--diagnostics`; they record only coarse app categories and timings, not audio or window contents.

## Build from source

Install stable Rust for Windows (the original build on Windows used the x86_64-pc-windows-gnu toolchain). In PowerShell:

    .\scripts\Build-Release.ps1

This builds the executable, embeds the multi-size icon and copies the startup scripts into `dist`. A regular `cargo build --release` also builds the app, but the post-build resource step gives it the custom icon.

    cargo test -- --test-threads=1

Some tests inspect the local Windows taskbar and create an offscreen meter; they need an interactive Windows session with Explorer. No test changes a real application's volume.

## License

This Rust implementation is distributed under the [MIT License](LICENSE), copyright © 2026 Kykystas (Stanislav Kosolapov). Third-party dependencies retain their respective licenses; see [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).

## Credits

Thanks to [srmrkN/TaskbarVolumeControl](https://github.com/srmrkN/TaskbarVolumeControl), the original inspiration. This is a separate Rust rewrite developed from the behavior of an earlier installed version, not an official release or fork of the current upstream project. The upstream README describes an MIT license. No upstream executable, icon or C# source is bundled here.

## По-русски

Наведи курсор на иконку приложения на панели задач и крути колёсико: меняется громкость только этого приложения. Не нужно открывать обычный микшер. Чтобы добавить программу в автозапуск, распакуй архив и запусти `Enable-Autostart.bat`. Настроить шаг громкости можно правым кликом по бирюзовой иконке в трее.
