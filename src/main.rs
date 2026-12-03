#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
use app_uninstaller::updater;

fn main() -> anyhow::Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    #[cfg(windows)]
    if args.first().is_some_and(|arg| arg == "--verify-rendering") {
        anyhow::ensure!(args.len() == 2, "Expected diagnostic output path");
        return app_uninstaller::software::verify(std::path::PathBuf::from(&args[1]));
    }
    #[cfg(windows)]
    if args.first().is_some_and(|arg| arg == "--verify-splash") {
        let frames = match args.as_slice() {
            [_, _] => None,
            [_, _, flag, directory] if flag == "--frames" => {
                Some(std::path::PathBuf::from(directory))
            }
            _ => anyhow::bail!("Expected --verify-splash REPORT [--frames DIRECTORY]"),
        };
        return app_uninstaller::software::verify_splash(
            std::path::PathBuf::from(&args[1]),
            frames,
        );
    }
    #[cfg(windows)]
    if args.first().is_some_and(|arg| arg == "--verify-session") {
        let [_, profile, report, options @ ..] = args.as_slice() else {
            anyhow::bail!(
                "Expected --verify-session PROFILE REPORT [--frames DIRECTORY | --reduce-motion]"
            );
        };
        let (frames, reduce_motion) = match options {
            [] => (None, false),
            [flag] if flag == "--reduce-motion" => (None, true),
            [flag, directory] if flag == "--frames" => {
                (Some(std::path::PathBuf::from(directory)), false)
            }
            _ => anyhow::bail!("Invalid fixture session options"),
        };
        return app_uninstaller::software::verify_session(
            std::path::Path::new(profile),
            std::path::PathBuf::from(report),
            frames,
            reduce_motion,
        );
    }
    #[cfg(windows)]
    if args.first().is_some_and(|arg| arg == "--screenshot") {
        use app_uninstaller::settings::Theme;

        let [_, path, flag, screen, options @ ..] = args.as_slice() else {
            anyhow::bail!(
                "Expected --screenshot PATH --screen NAME [--size WIDTHxHEIGHT] [--theme dark|light]"
            );
        };
        anyhow::ensure!(flag == "--screen", "Expected --screen");
        let mut size = [1120, 760];
        let mut theme = Theme::default();
        let pairs = options.chunks_exact(2);
        anyhow::ensure!(
            pairs.remainder().is_empty(),
            "Missing screenshot option value"
        );
        for pair in pairs {
            match pair[0].to_str() {
                Some("--size") => {
                    let raw = pair[1].to_string_lossy();
                    let (width, height) = raw
                        .split_once('x')
                        .ok_or_else(|| anyhow::anyhow!("Invalid size"))?;
                    size = [width.parse()?, height.parse()?];
                }
                Some("--theme") => {
                    theme = match pair[1].to_str() {
                        Some("dark") => Theme::Dark,
                        Some("light") => Theme::Light,
                        _ => anyhow::bail!("Expected a dark or light screenshot theme"),
                    };
                }
                _ => anyhow::bail!("Unsupported screenshot option"),
            }
        }
        return app_uninstaller::capture::run(
            std::path::Path::new(path),
            &screen.to_string_lossy(),
            size,
            1.,
            theme,
        );
    }
    if args.first().is_some_and(|arg| arg == "--apply-update") {
        anyhow::ensure!(args.len() == 1, "Unexpected update helper arguments");
        return updater::apply_helper().inspect_err(updater::report_helper_failure);
    }
    let cleanup = if args.first().is_some_and(|arg| arg == "--cleanup-update") {
        anyhow::ensure!(args.len() == 2, "Expected update cleanup directory");
        Some(std::path::PathBuf::from(&args[1]))
    } else {
        None
    };
    let args = if cleanup.is_some() { &[][..] } else { &args };
    let diagnostics = if args.len() >= 2 && args[0] == "--diagnostics" {
        Some(std::path::PathBuf::from(&args[1]))
    } else {
        None
    };
    let duration = if args.len() == 4 && args[2] == "--diagnostics-duration" {
        Some(args[3].to_string_lossy().parse::<u64>()?)
    } else {
        None
    };
    anyhow::ensure!(
        args.is_empty() || (diagnostics.is_some() && (args.len() == 2 || duration.is_some())),
        "Unsupported command arguments"
    );
    #[cfg(windows)]
    {
        let result = app_uninstaller::settings::data_dir()
            .and_then(|path| app_uninstaller::instance::InstanceGuard::try_acquire(&path));
        match result {
            Ok(Some(instance)) => {
                app_uninstaller::software::run(diagnostics, duration, instance, cleanup)
            }
            Ok(None) => {
                if let Some(directory) = cleanup {
                    updater::finish_cleanup_after_duplicate_launch(directory);
                }
                Ok(())
            }
            Err(error) => {
                show_startup_error(&error);
                Err(error)
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (diagnostics, duration, cleanup);
        anyhow::bail!("The desktop application supports Windows only")
    }
}

#[cfg(windows)]
fn show_startup_error(error: &anyhow::Error) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};

    let text: Vec<u16> =
        format!("AppUninstaller could not reserve exclusive access to its data.\n\n{error:#}")
            .encode_utf16()
            .chain(Some(0))
            .collect();
    // SAFETY: Both strings are NUL-terminated and live throughout the call.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            windows_sys::w!("AppUninstaller"),
            MB_OK | MB_ICONERROR,
        );
    }
}
