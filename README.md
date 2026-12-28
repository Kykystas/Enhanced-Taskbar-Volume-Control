# Enhanced Taskbar Volume Control

[English](README.md) · [Русский](README.ru.md)

<img src="assets/volume-scroll-256.png" width="84" alt="Enhanced Taskbar Volume Control icon">

**Hover. Scroll. Done.** Change the volume of an individual Windows application, or an individual browser tab, without switching to it or opening a volume mixer.

## Choose your edition

|  | Standard | Browser Edition |
|---|---|---|
| Scroll on a Windows taskbar button | Yes | Yes |
| Scroll on an individual browser tab | — | Yes, with companion extension |
| Browser extension required | No | Yes |
| System master volume unchanged | Yes | Yes |
| Download (Windows x64) | [Standard ZIP](https://github.com/Kykystas/Enhanced-Taskbar-Volume-Control/releases/download/v0.2.1/Enhanced-Taskbar-Volume-Control-0.2.1-win-x64.zip) | [Browser Edition ZIP](https://github.com/Kykystas/Enhanced-Taskbar-Volume-Control/releases/download/v0.2.1/Enhanced-Taskbar-Volume-Control-Browser-Edition-0.2.1-win-x64.zip) |

[Latest release and SHA-256 checksums](https://github.com/Kykystas/Enhanced-Taskbar-Volume-Control/releases/latest)

Both editions are native Windows applications written in Rust. They require no administrator rights, .NET runtime, service or driver installation. **Run only one edition at a time** to avoid two mouse hooks acting on the same wheel input.

## Everyday controls

1. Point at an application's button on the Windows taskbar (both editions), or a browser tab (Browser Edition).
2. Scroll up to raise volume, down to lower it. The default step is 5%; change it in the tray menu.
3. A compact, non-focus-taking volume indicator shows the result. The application or tab is not selected by this action.

Right-click the turquoise tray icon for 1%, 2%, 3%, 5%, 10%, 15% or 20% steps and Exit. If you do not see the icon, check the Windows hidden-icons arrow.

## Install Standard

1. Download and extract **Standard** to a permanent folder.
2. Exit any existing copy or other mouse-wheel volume utility.
3. Run `EnhancedTaskbarVolumeControl.exe`.
4. Optional: `Enable-Autostart.bat` makes it start at sign-in; `Disable-Autostart.bat` reverses that specific startup entry. For removal, exit the app, disable autostart and delete its extracted folder.

No browser change is needed for Standard. The original taskbar-only behavior remains available separately.

## Install Browser Edition

The Windows app detects the native browser tab under the mouse, while the extension applies the gain to eligible web audio/video elements in that tab. A normal web extension cannot receive wheel events over the browser's native tab strip by itself.

### Install the bundled unpacked extension

The **Browser Edition ZIP** contains the Windows application, native host, registration helper and complete local extension. Install the bundled unpacked extension manually in your browser. No store account or separate download is required.

1. Exit Standard and any other wheel-volume utility. Extract the **whole ZIP** to a permanent folder.
2. Open your browser's extensions manager (Chrome: `chrome://extensions`, Yandex: `browser://extensions`; other browsers: their own extensions manager).
3. Turn on **Developer mode**, choose **Load unpacked**, and select `browser-extension` from the extracted ZIP.
4. Double-click **`Register-Browser.bat`**. Enter the number of your browser (or several numbers, such as `1,8`), then `Y` to confirm. `A` selects all browsers found in standard installation locations. The helper validates the included extension ID automatically and registers its local host only for the selected browsers and any required shared Chromium registry location. No admin rights, PowerShell command, or extension ID lookup is needed.
5. Run `EnhancedTaskbarVolumeControl-Browser.exe`. Open a page playing regular HTML audio/video, hover its tab for a few hundred milliseconds, and scroll. The extension popup displays connection and enable status.

The native registration helper does not install extensions, change browser settings, weaken security policy, or enable autostart. If a previous version was registered from another folder, run its unregister helper (or use its advanced registration script with `-Unregister`) before registering the new folder. To update in place, exit the app and preserve the existing extraction path.
### Disable or remove

- Disable tab control from the extension popup first, to restore its media gains to 100%; reload any previously affected page if needed.
- Remove the extension in your browser. Exit Browser Edition from its tray menu.
- Double-click `Unregister-Browser.bat` and confirm. It removes only matching native host entries for this extracted folder.
- Optional `Enable-Browser-Autostart.bat` / `Disable-Browser-Autostart.bat` manage the separate Browser Edition shortcut. Disable any existing Standard or original-utility autostart before enabling Browser Edition. To go back, exit Browser Edition and run Standard again.

[Detailed Browser Edition setup, advanced PowerShell option, permission rationale and removal](BROWSER-EDITION.md).

## Browser compatibility: real Windows tests

The eight browser versions below were tested in isolated Windows Sandbox profiles with real native wheel input and two simultaneously playing, silent test media elements. Each run lowered **only the target background tab** from 0.60 to 0.51; the foreground tab remained at 0.80 and stayed selected. Ordinary webpage scrolling, duplicate-title safety and webpage ARIA tab imitations also passed. Chrome Stable accepted eight wheel notches 25 ms apart, with the exact final gain.

| Browser | Tested version | Native tab wheel |
|---|---|---|
| Chrome Stable | 159.0.8154.113 | Pass |
| Chrome Beta | 161.0.8219.4 | Pass |
| Microsoft Edge | 159.0.4402.78 | Pass |
| Brave | 159.1.101.68 | Pass |
| Vivaldi | 8.3.4191.64 | Pass |
| Opera One | 142.0.6098.63 | Pass |
| Opera GX | 142.0.6098.68 | Pass |
| Yandex Browser | 26.12.1.2556 | Pass |

All rows use the default horizontal native tab layout. Vertical/custom layouts, and mixed-DPI browser windows are not yet confirmed. Firefox is not supported. See [the QA record](QA-MATRIX.md) for what was measured and what was not.

## What the two volume controls mean

- **Taskbar:** adjusts the application's Windows Core Audio session volume, not the device's master volume. It needs an existing audio session and reliable process identification. Unknown/shared-host sessions are ignored if attribution is ambiguous.
- **Browser tab:** adjusts the eligible HTML audio/video elements by a relative gain. At 100% the website player's own volume is unchanged. For example, 50% means half the player's original volume, not half the Windows master volume. The browser feature does not capture audio or boost beyond 100%.

WebAudio-only apps, protected or special pages, inaccessible/new frames, closed shadow roots, and private/incognito windows are not guaranteed or are intentionally excluded. An ambiguous tab title or browser layout leaves wheel scrolling alone. The first notch on a cold hover can pass through until exact tab identity and media access are confirmed.

## Design, privacy and permissions

- Native Rust, Win32, UI Automation and Windows Core Audio; a separate hook and cached lookup avoid waiting on slow Windows volume writes.
- Browser Edition uses authenticated local native messaging and a local loopback connection. No audio recording, microphone access, analytics, ads or remote browsing-data transmission. It reads tab identity/titles and window geometry locally to match the exact tab; it does not scrape page text.
- Browser permissions: `tabs` for tab identity, `nativeMessaging` for the installed companion, `scripting` and HTTP/HTTPS host access to read/adjust media in the selected tab, and `storage` for local enabled/gain recovery state.
- Windows 11 x64 was used for testing. Standard was previously tested with two taskbars, Discord, Steam, Spotify and browsers. Windows 10 and other taskbar replacements have not been verified. Standard and Browser Edition settings are separate; optional diagnostics are local only.

## Build and test

Install stable Rust for Windows (the original Windows build uses `x86_64-pc-windows-gnu`). From PowerShell:

```powershell
# Standard -> dist/ (default Cargo features)
.\scripts\Build-Release.ps1

# Browser Edition -> dist-browser/ (separate feature and target directory)
.\scripts\Build-BrowserEdition.ps1
```

Run the isolated, non-desktop regression suite after building Browser Edition:

```powershell
.\scripts\Test-BrowserEdition.ps1
```

This covers the Standard pipeline, Browser Edition identity and IPC, native-host framing, mocked JavaScript media lifecycle, and a real host executable relay with a mock browser parent. Browser compatibility is verified separately using native Windows UI and actual browser processes. No live-user audio changes are required for these isolated checks.

## License and credits

MIT © 2026 Kykystas (Stanislav Kosolapov). See [LICENSE](LICENSE) and [third-party notices](THIRD-PARTY-NOTICES.txt).

Thanks to [srmrkN/TaskbarVolumeControl](https://github.com/srmrkN/TaskbarVolumeControl), the original inspiration. This is a separate Rust rewrite developed from the behavior of an earlier installed version, not an official release or fork of the current upstream project. The upstream README describes an MIT license. No upstream executable, icon or C# source is bundled here.