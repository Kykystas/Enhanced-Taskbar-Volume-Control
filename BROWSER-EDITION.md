# Enhanced Taskbar Volume Control • Browser Edition

**Separate build of the MIT-licensed Standard application; do not run both variants simultaneously.** The Browser Edition retains the same taskbar controls, but it can also adjust a web tab under the mouse pointer. It uses a small browser extension and the Windows native messaging companion. Firefox is not supported. The GitHub release includes the unpacked extension for manual installation.

## Setup

1. Close Standard or any other mouse-wheel volume utility from its tray menu (do not change its startup settings). Browser Edition intentionally shares its single-instance mutex to avoid double adjustment.
2. Extract the whole ZIP to a persistent local folder you control.
3. Open your intended browser's extensions manager (Chrome: `chrome://extensions`, Yandex: `browser://extensions`). Turn on developer mode, use **Load unpacked** and select `browser-extension`.
4. Double-click `Register-Browser.bat`. Select one or more browser numbers, or `A` for all detected installations, then confirm `Y`. It validates the public key's derived ID, confirms the bundled extension ID, and registers the local companion for your selected browsers. It runs without PowerShell or administrator rights. Some Chromium browsers use the shared Chrome NativeMessagingHosts location; this is explained before confirming.
5. Launch `EnhancedTaskbarVolumeControl-Browser.exe`. Hover over a native tab briefly, then scroll.

The helper refuses to replace a different registered installation. Unregister the old folder first or update in the same folder after closing the app. It does not install extensions or change browser settings.

### Advanced PowerShell registration (optional)

For automation or a different explicit extension ID, the original helper remains available. From PowerShell in the extracted folder:

```powershell
.\Register-BrowserHost.ps1 -ExtensionId pfflpmicoblhempodcdkdbhankjgnddm -HostExe .\etvc-browser-host.exe -Browsers Chrome,Yandex
```

Only use a different ID if the browser actually displays it for a separately authorized extension; the default bundled ID is validated automatically by the native helper. Omit PowerShell entirely when using the normal double-click installer. Do not change execution policy to run the optional script.
## Scope and limitations

- 100% is the website player's normal volume (not maximum Windows volume); 50% multiplies each HTML audio/video element's own volume by one half. There is no gain boost. At 100% the extension releases its media observers. A newly started stream/element in the already-controlled frame uses the same multiplier; an iframe created later or a closed shadow root may not receive the multiplier until another adjustment. Website volume controls remain separate; some websites read/modify the effective element volume themselves, so the baseline interaction may differ.
- Requires a native accessibility TabItem and a trusted matching browser window & extension tab identity. If the title, window geometry, extension snapshot or permission is uncertain, the app leaves the wheel alone. Identical titles in the same window and unsupported custom tab bars are rejected, not guessed. Normal browser tab bars use native TabItem and Tab ancestry. Yandex and Vivaldi use separately verified native accessibility structures (Vivaldi also supplies the exact numeric tab ID). Private/incognito windows are excluded. Vertical/custom tabs are supported only if their specific native accessibility structure is recognized; see QA-MATRIX.md for verified configurations.
- Controls regular HTTP/HTTPS pages with playing HTMLMediaElement in accessible frames. WebAudio-only applications, protected/special browser pages, and restricted frames are not promised; the extension does not capture audio or use tabCapture. If no eligible HTML media is detected, the wheel is not intercepted. No volume changes occur in other tabs by design.
- There is **no** forced extension installation or automatic setup of another browser. The extension requires permission to run on the site to control its media, and can be disabled from its popup; restricted permissions mean no change.
- Browser volume and Windows application volume are independent. Standard uses its original settings path/autostart; Browser Edition uses a separate settings path. The optional Browser Edition autostart script refuses to overwrite the Standard shortcut. Disable the extension before removing it to restore media gain to 100%; reload any previously affected tab if the extension was removed mid-session.

## Security / privacy

The extension reads normal-window tab titles, identity and geometry to match the exact native hovered tab. It injects a tiny isolated-world function only for probing/adjusting that specific tab. It does not read page text, collect audio, record microphone, visit tabs, or send browsing history over the internet. Native messaging and browser control use local IPC on loopback with an ephemeral random token stored in the user's local app data directory. The host manifest whitelists the explicitly chosen extension origin; neither the host nor the app exposes arbitrary process execution to websites or other extensions. No analytics, advertisements, accounts or tracking. Optional --browser-diagnostics records only numeric request indices, gains, status and process identifiers locally for troubleshooting, not tab titles or page data.

Permission justifications: tabs = match native title & window to exact tab, nativeMessaging = talk to the Windows companion, scripting + HTTP/HTTPS host permissions = find/adjust media only in the selected tab, storage = remember enable switch and session-local per-tab gain. No audio capture permission. The extension is installed locally and manually.

## Build and uninstall

PowerShell: scripts\Build-BrowserEdition.ps1 -Offline produces dist-browser independently of Standard. Standard uses its unchanged build script. Do not launch Browser Edition and Standard simultaneously.
Disable tab control in the extension popup, then remove the extension and close Browser Edition. Double-click `Unregister-Browser.bat` from the same directory and confirm; it removes only matching native host default registry values for this folder. The optional advanced PowerShell registration command can also be run with `-Unregister` and the same ID/browser list.

Do not delete the Standard settings or autostart shortcut. No uninstall registry entry or autostart is installed automatically. Optionally run Enable-Browser-Autostart.bat only after explicitly disabling Standard's autostart. Disable-Browser-Autostart.bat removes only a matching Browser Edition shortcut.
## Automated checks (no real browser claims)

- scripts\Test-BrowserEdition.ps1 runs these checks plus a mock browser-parent/native host executable round-trip. Individual commands:

- cargo test --lib --offline
- cargo test --features browser-edition --bin enhanced-taskbar-volume-control browser::tests --offline
- cargo test --features browser-edition --bin etvc-browser-host --offline
- node tests/browser-mock-regressions.cjs browser-extension/background.js

The Windows UI tests must be run separately in an isolated browser profile/sandbox; mocked JavaScript and Rust matching tests are not proof of actual browser compatibility.
