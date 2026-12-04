//! The parts of installing that only exist on Windows: shortcuts, the "Apps & features" entry,
//! launching as the normal user and the uninstaller deleting itself. On other systems these are
//! harmless no-ops so the rest of the installer can be built and tested anywhere.

use std::path::{Path, PathBuf};

pub struct Registration<'a> {
    pub version: &'a str,
    pub install_dir: &'a Path,
    pub exe: &'a Path,
    pub uninstaller: &'a Path,
    pub size_kb: u32,
}

#[cfg(windows)]
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\NoteSys";

/// `Start menu\Programs` for every user (the installer runs elevated).
pub fn start_menu_programs() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("ProgramData").map(|p| PathBuf::from(p).join(r"Microsoft\Windows\Start Menu\Programs"))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

pub fn public_desktop() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("PUBLIC").map(|p| PathBuf::from(p).join("Desktop"))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

pub fn program_files() -> PathBuf {
    std::env::var_os("ProgramFiles").map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}

pub fn make_shortcut(link: &Path, target: &Path, work_dir: &Path, description: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        if let Some(parent) = link.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut sl = mslnk::ShellLink::new(target).map_err(|e| format!("shortcut: {e}"))?;
        sl.set_working_dir(Some(work_dir.to_string_lossy().into_owned()));
        sl.set_icon_location(Some(target.to_string_lossy().into_owned()));
        sl.set_name(Some(description.to_string()));
        sl.create_lnk(link).map_err(|e| format!("shortcut: {e}"))
    }
    #[cfg(not(windows))]
    {
        let _ = (link, target, work_dir, description);
        Ok(())
    }
}

pub fn register_uninstall(r: &Registration) -> Result<(), String> {
    #[cfg(windows)]
    {
        use winreg::{RegKey, enums::*};
        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        let (key, _) = hklm.create_subkey(UNINSTALL_KEY).map_err(|e| format!("registry: {e}"))?;
        let s = |p: &Path| p.to_string_lossy().into_owned();
        let set = |name: &str, v: String| key.set_value(name, &v).map_err(|e| format!("registry: {e}"));
        set("DisplayName", "NoteSys".into())?;
        set("DisplayVersion", r.version.into())?;
        set("Publisher", "NoteSys".into())?;
        set("InstallLocation", s(r.install_dir))?;
        set("DisplayIcon", s(r.exe))?;
        set("UninstallString", format!("\"{}\" --uninstall", s(r.uninstaller)))?;
        set("QuietUninstallString", format!("\"{}\" --uninstall --silent", s(r.uninstaller)))?;
        for (n, v) in [("NoModify", 1u32), ("NoRepair", 1u32), ("EstimatedSize", r.size_kb)] {
            key.set_value(n, &v).map_err(|e| format!("registry: {e}"))?;
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = r;
        Ok(())
    }
}

pub fn unregister_uninstall() {
    #[cfg(windows)]
    {
        use winreg::{RegKey, enums::*};
        let _ = RegKey::predef(HKEY_LOCAL_MACHINE).delete_subkey_all(UNINSTALL_KEY);
    }
}

/// Where NoteSys is installed according to the "Apps & features" entry, if it is.
pub fn registered_install_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        use winreg::{RegKey, enums::*};
        let key = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(UNINSTALL_KEY).ok()?;
        let dir: String = key.get_value("InstallLocation").ok()?;
        Some(PathBuf::from(dir))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Start NoteSys as the signed-in user, not elevated: Explorer launches it on our behalf.
pub fn launch(exe: &Path) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer.exe").arg(exe).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new(exe).spawn();
    }
}

/// A running program cannot delete its own file, so a detached process deletes it via environment
/// variables (never interpolating file paths into a shell command line).
pub fn delete_self_later(exe: &Path, dir: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                "Start-Sleep -Seconds 2;                  if ($env:NOTESYS_DEL_EXE) { Remove-Item -LiteralPath $env:NOTESYS_DEL_EXE -Force -ErrorAction SilentlyContinue };                  if ($env:NOTESYS_DEL_DIR) { Remove-Item -LiteralPath $env:NOTESYS_DEL_DIR -ErrorAction SilentlyContinue }",
            ])
            .env("NOTESYS_DEL_EXE", exe.as_os_str())
            .env("NOTESYS_DEL_DIR", dir.as_os_str())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = std::fs::remove_file(exe);
        let _ = std::fs::remove_dir(dir);
    }
}

/// Make `.notes` files open with NoteSys (double-click and "Open with").
pub fn register_file_type(exe: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        use winreg::{RegKey, enums::*};
        let err = |e: std::io::Error| format!("registry: {e}");
        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        let (classes, _) = hklm.create_subkey(r"Software\Classes").map_err(err)?;
        let (ext, _) = classes.create_subkey(".notes").map_err(err)?;
        ext.set_value("", &"NoteSys.Notebook").map_err(err)?;
        ext.set_value("Content Type", &"application/x-notesys-notebook").map_err(err)?;
        let (prog, _) = classes.create_subkey("NoteSys.Notebook").map_err(err)?;
        prog.set_value("", &"NoteSys notebook").map_err(err)?;
        let (icon, _) = prog.create_subkey("DefaultIcon").map_err(err)?;
        icon.set_value("", &format!("\"{}\",0", exe.display())).map_err(err)?;
        let (cmd, _) = prog.create_subkey(r"shell\open\command").map_err(err)?;
        cmd.set_value("", &format!("\"{}\" \"%1\"", exe.display())).map_err(err)?;
        notify_associations_changed();
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = exe;
        Ok(())
    }
}

/// Undo [`register_file_type`], leaving `.notes` alone if another program has taken it over.
pub fn unregister_file_type() {
    #[cfg(windows)]
    {
        use winreg::{RegKey, enums::*};
        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        if let Ok(classes) = hklm.open_subkey_with_flags(r"Software\Classes", KEY_ALL_ACCESS) {
            let owned = classes.open_subkey(".notes").ok().and_then(|k| k.get_value::<String, _>("").ok()).is_some_and(|v| v == "NoteSys.Notebook");
            if owned {
                let _ = classes.delete_subkey_all(".notes");
            }
            let _ = classes.delete_subkey_all("NoteSys.Notebook");
        }
        notify_associations_changed();
    }
}

#[cfg(windows)]
fn notify_associations_changed() {
    use windows_sys::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
    // SAFETY: both item pointers may be null for SHCNE_ASSOCCHANGED.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null()) };
}
