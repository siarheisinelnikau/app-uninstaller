# Architecture

The application is a Windows-first Rust binary. `main.rs` dispatches the desktop UI, explicit `--apply-update` helper, bounded `--screenshot` capture, or isolated `--verify-rendering` diagnostics. No inventory, uninstaller, network request or self-replacement runs during unit tests or compilation.

Ordinary launch, live diagnostics, and update restarts acquire an exclusive OS file lock in the profile's AppUninstaller data directory before creating a window or starting the worker. The desktop and worker share ownership of the handle, and process termination releases it. A duplicate ordinary launch signals the owner before it loads settings or creates a window. A native event scoped to the lock file holds requests during startup. Once the primary window is registered, a Windows message wakes its event loop even while the window is minimized. The host restores and presents that window on its original UI thread. The fixture session diagnostic uses a dedicated lock and supplied settings without a live worker. If an ordinary launch wins an update restart race, the updater's explicit cleanup invocation can finish its private staging cleanup without creating a second session.

## Boundaries

| Module | Responsibility | Effects |
| --- | --- | --- |
| `inventory.rs` / `windows_inventory.rs` | Installed application models; typed, bounded HKCU/HKLM and WOW64 reads; local icon extraction | Read-only registry/files and GDI icon extraction |
| `command.rs` | Validated uninstall planning/revalidation, typed launch errors, process observation and explicit UAC launch | Creation only in `spawn` / `spawn_elevated`; owned process handle without waiting for exit |
| `removal.rs` | Registration observation state, confirmation thresholds, bounded deadlines and finite row progress | Pure model; injected time and observations |
| `leftovers.rs` | Ownership capture, bounded manifest/SHA-256, post-uninstall review, quarantine/recovery | Read-only discovery separated from explicit rename/journal operations |
| `settings.rs` | Startup update preference, per-user data location | Small JSON read; atomic replacement on save |
| `instance.rs` | Exclusive ownership of a desktop data profile | Stable lock file and kernel-managed exclusive handle |
| `updater.rs` | Product configuration and sleeping-worker adapters to `rust-auto-updator` | No local network/download/replacement implementation |
| `worker.rs` | Serial operation sequencing and revalidation | One worker, two queued commands, sixteen result messages |
| `ui.rs` / `ui/inventory_view.rs` | Desktop presentation and inventory search/sort results | Sends explicit commands; uploads prepared icon textures |
| `ui/startup.rs` / `design.rs` | Launch scene and shared visual roles | Procedural steel drawn as one antialiased mesh per frame for the existing CPU renderer |
| `software.rs` / `repaint.rs` | Reactive winit host, CPU rasterizer, retained bitmap, Win32 GDI and scheduling | Native window/presentation; optional bounded diagnostic counters |
| `capture.rs` | Actual production UI rendered offscreen with isolated fixtures | Writes a selected client-area PNG and metadata, then exits |

The worker sleeps on channel receive when idle. During one active removal it uses a one-second receive timeout, nonblocking `RunningUninstaller::try_wait` and a read-only probe of the exact registration in both registry views. No inventory/icon rescan runs on that timer. Only changed status or errors publish an event and wake egui. Long update operations and additional removals are disabled during observation.

At startup the worker publishes saved appearance as soon as settings are read, then sends the initial inventory and warnings when ready. The host shows the window as soon as it receives the preferences, without waiting for inventory. An enabled splash starts its clock when the first client frame is presented, even when inventory is already ready. The clock follows the wall clock, so a late frame skips ahead rather than stretching the 1.72-second scene. A 3x3 grid of steel app tiles settles in; the centre tile lifts and dissolves into accent dust while a scan under the name clears leftover ticks; the neighbours close the gap, two rings leave the empty slot, and an iris opens from it onto the Applications view. Applications is laid out under the opaque scene from its first frame, so its text and raster are ready when the iris opens; it is revealed in place rather than scaled, because a transformed view would be rasterized again on every frame of the iris. The static backdrop and halo are separate primitives that the CPU rasterizer keeps between frames, and the window stays DWM-cloaked until its first frame is presented, so Windows never shows an unpainted client area. The tiles, glows and gradients are generated geometry, without bundled artwork. A click or Escape runs the 340 ms ending at once; a disabled splash preference and reduced motion lead directly to Applications. The scene stops requesting frames when it ends. The window host continues to suppress layout and presentation when hidden.

Window placement is stored separately from appearance preferences. The host saves the normal window bounds from the active client, uses the destination monitor's DPI on the next launch, and clamps to the Windows work area. Settings is a page within the same native window.

The UI uses filtered/sorted index snapshots and virtual rows for the installed-app list. A viewport layout reserves each row's current height but only constructs visible row widgets, allowing one removed row and its gap to collapse without rebuilding hundreds of widgets. It does not scan the registry/filesystem, hash files, wait for uninstallers, or perform network work in a frame callback. Snapshots are cloned only when submitting work or publishing a changed result. Busy spinners repaint during pending work; the idle app does not request continuous redraws. A bounded isolated runtime gate measured zero settled UI/raster/presentation work in visible, hidden and restored states after a live fixture transition. Hands-on responsiveness, native scaling and broader platform compatibility remain separate checks.

## Removal observation

The observer requires two consecutive absent registration probes before reporting removal. Either registry view still containing the key means present. Permission/read errors mean unknown, never absent. Reappearance or uncertainty cancels confirmation and the UI countdown. Neither a missing uninstaller file nor a zero process exit code proves removal. A failed launch starts observation with an explicit error; no publisher process is claimed to be running.

The row is marked removed immediately after confirmation, held for ten seconds with one-second label updates, then faded/clipped and collapsed over 260 ms. Only that finite transition requests animation frames. Expired rows are removed from the inventory; their session timestamps prevent a later completion event from resurrecting them. Full Refresh preserves a pending grace row but cancels it if the registration is present again. Hidden windows consume changed worker state without rendering; elapsed row transitions finish on the next visible update.

Observation ends after a confirmed registration has been absent for at least 12 seconds and the launched process has stopped, after two minutes following an unconfirmed exit/failed launch, or at the 30-minute absolute deadline. `Stop watching` ends observation without killing a process. Dropping a child handle never terminates the uninstaller. This tracks one selected removal, including a detached launcher's registration changes, rather than every application on the system.

## Administrator retry

Normal launch preserves the original `io::Error` through context. Only OS error 740 creates a worker-owned pending administrator offer; access denied, missing files and text containing “740” do not. The offer retains the approved app identity, plan and captured evidence. Its explicit retry command carries only the selected app ID, never an executable supplied by the UI.

Before requesting UAC, a fresh complete inventory must still match the reviewed command, installation location, name, publisher and inspection-only status. If the registration is already gone, observation continues without launching anything. Changed or unreadable registrations refuse the retry. `ShellExecuteExW` receives a direct executable and separate arguments with the `runas` verb, `SEE_MASK_NOCLOSEPROCESS`, `SEE_MASK_NOASYNC` and `SEE_MASK_FLAG_NO_UI`. COM is initialized/uninitialized on the worker; the UI thread does not wait on the Windows prompt. There is no command interpreter, application relaunch, manifest elevation or privileged cleanup helper.

Standard and elevated launches both use an owned Windows process handle. `WaitForSingleObject(..., 0)` distinguishes a running process from a completed one before reading its exit code. Handles are closed without termination. A successful Shell launch may return no handle: registration observation still works, but leftover evidence is not exposed without a known process exit. OS error 1223 produces a non-error canceled state with another explicit retry; it never starts a second process automatically. Confirmation of removal, stopping observation or its deadline withdraws the offer.

## Ownership and quarantine

Capture must establish all of: a registered installation folder; exact normalized folder/application name; a direct registered EXE uninstaller inside that folder; an allowed direct parent; no shared/protected root, reparse ancestry or other installation overlap. The entire bounded tree is read and ordinary file contents are hashed before the uninstaller starts. Registry reads are repeated before each effectful step. Partial inventories block destructive workflow steps. Nameless registrations with install locations remain in the model as inspection-only entries so that they still protect overlapping folders.

The worker exposes the captured snapshot only after confirmed registration absence and a known process exit, excluding restart-required codes. The user separately confirms that all publisher windows have finished and requests review; a parent process exit alone cannot establish that detached children are done. A fresh complete inventory must still find the registration gone; a matching entry in another view or another installation using the directory blocks the action. Remaining paths must be an unchanged subset of the captured tree, including empty directories. A new/changed entry rejects the whole suggestion. A further complete inventory and manifest comparison run immediately before quarantine. Observation never starts cleanup automatically.

Quarantine uses a unique sibling destination and `rename`, not copy/delete. The recovery record is created exclusively, written and flushed before renaming. A crash before rename leaves a harmless pending journal; a crash after rename leaves enough paths/hashes for recovery. The JSON record stores original/destination paths, application name, UUID and remaining tree fingerprints. Restore validates the destination naming/parent relationship, checks the complete quarantine manifest, and refuses to overwrite the original location. No recursive deletion or registry removal exists in this code.

The registry is a publisher-provided evidence source, not an authenticity guarantee. A hash proves unchanged bytes, not that a file contains no user data. Folder review and explicit consent remain necessary. Reparse checks and hashes do not provide a handle-based, adversarially atomic tree transaction. Same-user malicious mutation and privileged interference are outside the first version's guarantees; no elevated helper expands its privileges.

## Update lifecycle

Startup loads preferences before deciding whether to check. Corrupt/unavailable settings disable the startup request for that session and expose the error. A stable-release check uses the canonical public GitHub API, no login/token, numeric SemVer and an exact x64 portable asset name. Drafts/prereleases are excluded; errors, 404s, rate limits and missing compatible/checksummed assets are not treated as up-to-date results.

Download is initiated by a button and runs on the existing worker. The sibling `rust-auto-updator` owns stable-release selection, canonical URLs, bounded HTTPS, digest/checksum agreement, complete PE/architecture validation, staging and atomic Windows replacement/rollback. `updater.rs` supplies only product identity, the 150 MiB limit, staging names and host adapters. UI clones share one prepared payload; the core cleans unhanded staging when the last owner drops it. Explicit Restart hands off only the verified payload, then the UI exits.

The helper protocol is dispatched before the GUI. Updated startup accepts `--cleanup-update`; cleanup begins after native host initialization. Existing settings and quarantine journals are untouched. Old versions used their old executable as helper, so their positional plan protocol remains contained in that old binary; the new host needs no duplicated old installer. The adapter still reads reports retained by older helpers. No update/helper is executed during development tests. Shared-core regression coverage lives in its own repository; real published-release download/replacement/restart remains unverified.

## Implementation references

- [Microsoft uninstall registry properties](https://learn.microsoft.com/en-us/windows/win32/msi/uninstall-registry-key)
- [Rust Windows command argument handling](https://doc.rust-lang.org/std/os/windows/process/trait.CommandExt.html#tymethod.raw_arg)
- [Microsoft ShellExecuteExW](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shellexecuteexw)
- [Microsoft SHELLEXECUTEINFOW flags, runas and process handle](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/ns-shellapi-shellexecuteinfow)

The application title/window mark and UI arrangement are original code. Publisher icons are read from each installed application's registration, when available; no competitor assets are bundled.

## CPU rendering and redraw boundaries

The Windows dependency graph contains no eframe/glow/glutin/wgpu renderer. egui builds clipped shapes; `egui_software_backend` rasterizes on the CPU; softbuffer's Win32 implementation presents via GDI. Windows composition remains the operating system's responsibility. AccessKit is initialized while the native window is still invisible, before its first show. The product uses the installed Segoe UI font when available, with bundled egui fonts as fallback; no Windows font file is redistributed.

The host sleeps in `Wait`/`WaitUntil`, preserves finite egui deadlines, coalesces queued redraw requests and discards stale repaint generations. High-frequency input is coalesced to the monitor cadence; this does not schedule periodic idle frames. Mouse buttons and keys are handled promptly. Shape, scale, size and texture changes invalidate the cached CPU scene. Equal scenes skip rasterization and input-driven presentation. OS exposure can blit the retained bitmap. Hidden/minimized windows retain dirty state and stop UI layout, rasterization and presentation until restoration.

`--verify-rendering` initializes the normal host with 840 in-memory registrations and no worker. One removed fixture row uses the live clock to finish its countdown and collapse before the visible phase can settle. Its own finite diagnostic events hide/restore that disposable window. Reports count UI passes, actual rasterizations, presentations, exposure blits, wakeups and input events separately; CPU is sampled off the UI thread. These fixture results do not certify real uninstaller I/O, live icon enumeration, input timing or every graphics/Windows configuration.

`--screenshot` uses the same `Desktop::update`, visual system, fonts and CPU rasterizer without creating a native window. It uses no worker, registry, network or normal settings. Stable layout must be reached within 12 frames and five seconds. The parent capture script applies a 20-second process timeout. The resulting PNG verifies only the rendered client area, not native chrome or interactive behavior.

Worker results are drained from native user events independently of layout, including while hidden. Dirty state and texture updates are kept for the next visible frame. A user-initiated updater exit can complete without forcing a hidden frame. Restore/resize sets an exposure flag so a coalesced native paint request still gets the retained bitmap.
