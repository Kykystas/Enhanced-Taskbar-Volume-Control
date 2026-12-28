# Enhanced Taskbar Volume Control • Browser Edition

**Separate build of the MIT-licensed Standard application; do not run both variants simultaneously.** The Browser Edition retains the same taskbar controls, but it can also adjust a web tab under the mouse pointer. It uses a small browser extension and the Windows native messaging companion. Firefox is not supported. The GitHub release includes the unpacked extension for manual installation.

## Setup

1. Close the Standard app from its tray menu (do not change its startup settings). Browser Edition intentionally shares its single-instance mutex to avoid double adjustment.
2. Extract the Browser Edition ZIP to a persistent local folder you control.
3. Launch EnhancedTaskbarVolumeControl-Browser.exe.
4. Open your intended Chromium browser's extensions manager. Turn on developer mode, use **Load unpacked** and select the included browser-extension folder. Verify the extension ID there.
5. In PowerShell, from the extracted folder, run (substitute the ID displayed in the browser):

   .\Register-BrowserHost.ps1 -ExtensionId <32-letter-ID> -HostExe .\etvc-browser-host.exe

   This registers only this companion and that exact extension origin for Chromium-family browser native messaging under the current user. It does not install or force the extension into any browser. The bundled manifest carries a public key to keep the unpacked extension ID stable.

6. Open two pages playing HTML audio/video, move the pointer over a native browser tab, pause briefly for targeting (about 100–300 ms), and scroll vertically by a notch. The app shows the target and resulting percentage without selecting the tab. Scroll up to raise, down to lower. The default step is 5%; change it in the tray menu.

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
Close Browser Edition and disable/remove the browser extension, then run (same directory and ID):

.\Register-BrowserHost.ps1 -ExtensionId <32-letter-ID> -HostExe .\etvc-browser-host.exe -Unregister

Only matching host registrations are removed. Do not delete the Standard settings or autostart shortcut. No uninstall registry entry or autostart is installed automatically by this preview. Optionally run Enable-Browser-Autostart.bat only after explicitly disabling Standard's autostart. Disable-Browser-Autostart.bat removes only a matching Browser Edition shortcut.

## Automated checks (no real browser claims)

- scripts\Test-BrowserEdition.ps1 runs these checks plus a mock browser-parent/native host executable round-trip. Individual commands:

- cargo test --lib --offline
- cargo test --features browser-edition --bin enhanced-taskbar-volume-control browser::tests --offline
- cargo test --features browser-edition --bin etvc-browser-host --offline
- node tests/browser-mock-regressions.cjs browser-extension/background.js

The Windows UI tests must be run separately in an isolated browser profile/sandbox; mocked JavaScript and Rust matching tests are not proof of actual browser compatibility.
