# AppUninstaller — release notes

## 0.3.2 — animated launch

Adds a short animated app archive with a direct skip action and support for the Windows animation preference. See the [0.3.2 release description](../release/notes/0.3.2.md).

## 0.3.1 — optional launch splash

Adds a saved **Show splash screen on launch** preference in Settings. Disabling it opens the Applications view while the inventory loads. See the [0.3.1 release description](../release/notes/0.3.1.md). Windows x64 portable package `AppUninstaller-v0.3.1.exe`.

## 0.3.0 — startup and single-session launches

Adds a branded loading view that gives way to the inventory as soon as it is ready, plus exclusive desktop ownership of the Windows data profile. See the [0.3.0 release description](../release/notes/0.3.0.md). Windows x64 portable package `AppUninstaller-v0.3.0.exe`.

## 0.2.0 — six languages and light/dark themes

Adds persisted, immediate display preferences in Settings. The embedded catalog covers English, Russian, French, German, Spanish and Italian across application/removal/recovery/update workflows. See the [0.2.0 release description](releases/v0.2.0.md) for changes and verification limits. Windows x64 portable package: `AppUninstaller-v0.2.0.exe`.

## Historical local release drafts

These versions are local and unpublished. There is no preceding published release or verified remote comparison baseline.

## 0.1.2 — explicit administrator retry

Changes since the local 0.1.1 implementation (`d834937`). Windows x64 portable package: `AppUninstaller-v0.1.2.exe`.

### Added

- Handle Windows error 740 with **Run as administrator…** for the reviewed uninstaller. Only a separate user action requests UAC; AppUninstaller keeps its permissions and session.
- Revalidate the registration and approved command before requesting elevation. A changed registration refuses launch; one already removed is observed without a redundant launch.
- Show a clear canceled state when UAC is dismissed and allow another explicit retry. Track an elevated process through its native handle while retaining automatic registration observation and the removal countdown.

### Verification and limits

Formatting, Clippy and 35 tests passed, including OS error classification, stale approval refusal, canceled-state handling and a read-only native handle check on the test process itself. Actual UAC approval and an elevated publisher uninstaller were not executed. Application-generated fixture screenshots cover permission-required and canceled states; see [verification](VERIFICATION.md) for current rendering evidence and deferred interactive checks.

## 0.1.1 — removal status and list lifecycle

Changes since the local 0.1.0 implementation (`c46a30a`). Windows x64 portable package: `AppUninstaller-v0.1.1.exe`.

### Added

- Observe the selected Windows uninstall registration automatically, including after a detached launcher exits. Two consecutive absent checks confirm removal; read errors and a returning registration keep the item visible.
- Mark confirmed removals in the list immediately, show a ten-second countdown, then fade and collapse the row over 260 ms. Neighboring rows move up and rendering returns to idle.
- Stop observation without terminating the publisher's process. Observation has finite deadlines and checks only the selected registration once per second, without inventory/icon rescans or repaints for unchanged results.

### Fixed

- Missing uninstaller files now show a launch failure without leaving a stale “waiting for the publisher” message. Missing files and process exit codes alone never claim successful removal.
- Show the active removal state in the details instead of inviting another launch. Keep leftover review separate and unavailable until registration absence and a suitable process exit are observed.
- Preserve the grace row during Refresh, cancel it when the registration returns, and prevent a final observer event from resurrecting an expired row.

### Verification and limits

Formatting, Clippy and 29 fixture tests passed. Real application-generated screenshots cover all removal states. The exact packaged EXE passed the isolated CPU/GDI visible/hidden/restore gate after a live fixture collapse, with zero settled UI/raster/presentation work. No real app was uninstalled and no update was installed; publisher behavior, native registry observation and hands-on interaction still require disposable-program validation. See [verification](VERIFICATION.md) and [manual tests](MANUAL_TESTS.md).

## 0.1.0 — initial implementation

### Added

- Review classic Windows applications from current-user and machine-wide uninstall registrations in both registry views, with search, sorting and available publisher/version/size/icon metadata.
- Inspect the exact registered uninstaller before explicitly running it. MSI product registrations use interactive Windows Installer removal; ambiguous and shell-based commands are refused.
- Capture bounded ownership evidence before removal and review unchanged installation-folder leftovers with path-level explanations and SHA-256 fingerprints.
- Move an explicitly selected, revalidated folder into same-volume quarantine and restore it without overwriting existing files. Recovery journals persist between launches.
- Configure background startup update checks, perform manual checks, view release notes and initiate a checksummed download/restart installation. Retain the previous EXE and roll back replacement/restart failures.
- Package a Windows x64 standalone `AppUninstaller-v0.1.0.exe` with checksum and open-source notices. Source and application use English.

### Improved during local review

- Replaced the OpenGL host with CPU rasterization and GDI presentation. Settled visible/hidden/restored fixture windows stop layout, rasterization and presentation; unchanged scenes reuse cached pixels.
- Improved typography, contrast, navigation and spacing. The uninstall review action stays visible at the minimum window size; technical explanations are disclosed when needed.
- Added bounded offscreen screenshot capture and an isolated runtime rendering check, without desktop automation or effects on installed applications.

## Requirements and current limits

Windows x64; the application uses CPU rendering with Win32 GDI, with no OpenGL/DirectX context. Administrator retry requests UAC only for a previously reviewed uninstaller; AppUninstaller and quarantine keep their current permissions. Leftover suggestions deliberately exclude uncertain ownership, shared/system/document locations, custom/vendor-nested installation folders and registry values. Quarantine preserves disk usage and does not undo the publisher's uninstall.

Complete the deferred manual checks before public distribution. No release has been created or uploaded.
