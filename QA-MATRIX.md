# Browser Edition QA record

Windows x64, 28 December 2026. The test matrix was run with disposable profiles in Windows Sandbox, before releasing v0.2.0. The unpacked extension and exact tested Browser Edition binaries are bundled in the v0.2.0 release; Cargo package metadata was subsequently bumped to 0.2.0 without changing runtime implementation. A rebuild from the tagged source may have a different binary hash because of the version/build metadata.

## Method

- A disposable Windows Sandbox guest, with an isolated Windows desktop and separate fresh browser profiles. Browser executables mounted read-only or vendor-signed installers installed in the guest only. No Firefox testing.
- Guest output muted and the two local test players used zero-amplitude looping WAVs; real HTML audio elements were playing, with initial element volume A=0.8, B=0.6. CDP read the actual element properties. This verifies programmatic volume changes, not perceived audible attenuation.
- Real native TabItem/accessibility hit testing and guest mouse wheel input. Target an inactive browser tab without selecting it. Three down notches at default 5% should produce B=0.51 (85% of original), while A stays 0.8 and remains active.
- Negative tests: ordinary webpage wheel scroll proceeds, same-title tabs leave volume unchanged, and a webpage ARIA TabItem imitation is not treated as actual browser chrome. No external browsing data in fixtures.

## Results

All eight requested browsers passed the same final executable build and same unpacked extension, in their default horizontal native tab bar configuration.

| Browser | Tested version | 3 down notches | Other tab and active tab | Content wheel | Ambiguous duplicate | Page ARIA spoof |
|---|---|---|---|---|---|---|
| Chrome Stable | 159.0.8154.113 | 0.60 -> 0.51 | 0.80 / unchanged | Pass | Pass | Pass |
| Chrome Beta | 161.0.8219.4 | 0.60 -> 0.51 | 0.80 / unchanged | Pass | Pass | Pass |
| Microsoft Edge | 159.0.4402.78 | 0.60 -> 0.51 | 0.80 / unchanged | Pass | Pass | Pass |
| Brave | 159.1.101.68 | 0.60 -> 0.51 | 0.80 / unchanged | Pass | Pass | Pass |
| Vivaldi | 8.3.4191.64 | 0.60 -> 0.51 | 0.80 / unchanged | Pass | Pass | Pass |
| Opera One | 142.0.6098.63 | 0.60 -> 0.51 | 0.80 / unchanged | Pass | Pass | Pass |
| Opera GX | 142.0.6098.68 | 0.60 -> 0.51 | 0.80 / unchanged | Pass | Pass | Pass |
| Yandex Browser | 26.12.1.2556 | 0.60 -> 0.51 | 0.80 / unchanged | Pass | Pass | Pass |

Chrome Stable rapid burst: eight notches sent 25 ms apart, eight accepted native events and ACK gains of 95/90/85/80/75/70/65/60; B 0.60 -> 0.36 (exact), A 0.80 still selected, B still hidden. Ordinary content scroll advanced 300 px, with A volume unchanged. No audio perception reported; fixture WAV contained zero samples and guest output was muted.

Test build identity (SHA-256):

- Main executable: `81E3F43C98AB0D30D941D8C23229357F1E6EDB218D89B5D3D7B722EF19700C4E`
- Native host: `2C13E7FD3A6CF250CB65836380DDB7CD6124F04BE98F1279D328C24688ACCBC0`
- Extension background.js: `8E8F0CFAC3DDD3CB4222FBC52DF7F05BEDF7E386ECDB8150FD3F9EBBC93452E2`

Vertical layouts, nonstandard tab bars, multiple monitors/mixed DPI, and actual audible attenuation are not part of this matrix. No screenshot is asserted as proof of the volume feedback overlay; the positive evidence is native hook ACK and direct media-state telemetry.

## Automated regression testing

- Standard `cargo test --lib --offline`: 5/5 passed.
- Standard executable pure audio/pipeline/UI-model tests: 13/13 passed. Three desktop-interaction tests were intentionally excluded from the non-interactive regression suite.
- Browser Edition Rust matching/IPC tests: 15/15 including exact Edge memory label and Yandex accessibility class checks.
- Native host framing/validation tests: 8/8 passed.
- v0.2.1 native registration helper: 6/6 tests passed, including SHA-256 ID derivation, browser selection/scope, conflict preflight and rollback, matching-only removal and a real registry read/write/delete using a dedicated temporary test key (removed after testing). Both batch entry points tested in a folder with spaces in dry-run mode; wrong browser selection and a tampered public key failed without writing a manifest.
- JS mocked lifecycle and privacy regressions: 10/10 passed.
- Native executable test with a mock browser-parent process: three real stdio/native-framing and authenticated loopback exchanges without reconnect, passed.
- Standard default feature build check passed. The new release retains the Standard build without Browser Edition features. Real Windows taskbar interaction was not exercised in this browser QA matrix.
- Optional development registration/autostart helper safety was checked in isolated temporary paths and the sandbox.

## Known limitations and release gates

See BROWSER-EDITION.md. HTMLMediaElement volume is a relative multiplier, not a universal tab mixer. WebAudio-only applications, DRM/protected pages, inaccessible frames, changing custom tab structures, ambiguous titles or private windows are not guaranteed/are intentionally excluded. First cold-hover scroll can pass through until exact capability is confirmed. The release provides manual unpacked extension installation. v0.2.1 contains the same verified Browser Edition and Standard runtime bytes, adding a separately tested native registrar and batch launchers. No public compatibility claim should exceed verified browser/version/layout combinations.