//! What installing and uninstalling actually do. Plain functions over a [`Layout`] so the whole
//! thing can be tested against a temporary directory.

use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use crate::services::{CHOICES_FILE, Service, Where, notesys_folder};
use crate::{payload, platform};

pub(crate) fn is_service_installed(svc: Service, w: &Where) -> bool {
    if svc.sync_folder(w).is_some() {
        return true;
    }
    let pf = |rel: &str| {
        ["ProgramFiles", "ProgramFiles(x86)"]
            .iter()
            .filter_map(std::env::var_os)
            .any(|b| Path::new(&b).join(rel).exists())
    };
    let local = |rel: &str| w.local_app_data.as_ref().is_some_and(|b| b.join(rel).exists());
    match svc {
        Service::ICloud => pf("Common Files/Apple") || pf("iCloud"),
        Service::GoogleDrive => pf("Google/Drive File Stream"),
        Service::OneDrive => local("Microsoft/OneDrive/OneDrive.exe") || pf("Microsoft OneDrive"),
        Service::Dropbox => pf("Dropbox/Client/Dropbox.exe") || local("Dropbox"),
        Service::ProtonDrive => {
            pf("Proton/Proton Drive")
                || local("Programs/Proton Drive")
                || local("Proton/Proton Drive")
        }
    }
}

fn choices_to_json(ids: &[Service]) -> String {
    let list: Vec<String> = ids.iter().map(|s| format!("\"{}\"", s.id())).collect();
    format!("{{\"services\":[{}]}}", list.join(","))
}

pub const APP_NAME: &str = "NoteSys";
pub const EXE_NAME: &str = payload::APP_EXE;
pub const UNINSTALLER_NAME: &str = "Uninstall.exe";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The three places NoteSys uses.
#[derive(Clone, Debug)]
pub struct Layout {
    /// The program: `C:\Program Files\NoteSys`.
    pub install_dir: PathBuf,
    /// Caches and logs: `%LOCALAPPDATA%\NoteSys`.
    pub local_data: PathBuf,
    /// The user's notebooks and profile: `Documents\NoteSys`.
    pub user_data: PathBuf,
}

impl Layout {
    pub fn resolve(install_dir: PathBuf) -> Self {
        let local_data = dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join(APP_NAME);
        // Same rule as the app itself (NOTESYS_DATA_DIR overrides Documents).
        let user_data = match std::env::var_os("NOTESYS_DATA_DIR") {
            Some(p) => PathBuf::from(p),
            None => dirs::document_dir().map(|d| d.join(APP_NAME)).unwrap_or_else(|| local_data.clone()),
        };
        Self { install_dir, local_data, user_data }
    }
    pub fn exe(&self) -> PathBuf {
        self.install_dir.join(EXE_NAME)
    }
    pub fn uninstaller(&self) -> PathBuf {
        self.install_dir.join(UNINSTALLER_NAME)
    }
}

pub fn default_install_dir() -> PathBuf {
    platform::program_files().join(APP_NAME)
}

#[derive(Clone, Debug)]
pub struct Options {
    pub start_menu: bool,
    pub desktop: bool,
    /// Open `.notes` files with NoteSys.
    pub associate: bool,
    /// The program file to copy (without its payload) as `Uninstall.exe`; `None` skips it.
    pub uninstaller_from: Option<PathBuf>,
    /// Register with Windows ("Apps & features") and create shortcuts. Off for portable/test runs.
    pub shell: bool,
    /// Uninstall only: also delete the user's notebooks and profile.
    pub delete_user_data: bool,
    /// Cloud services the user picked: missing apps are installed with winget and each gets a
    /// `NoteSys` folder inside its sync folder.
    pub cloud: Vec<Service>,
    /// The winget program (a test swaps in a stand-in).
    pub winget: PathBuf,
    /// Where to look for the services' folders; `None` = this computer.
    pub places: Option<Where>,
}

impl Default for Options {
    fn default() -> Self {
        Self { start_menu: true, desktop: true, associate: true, uninstaller_from: std::env::current_exe().ok(), shell: true, delete_user_data: false, cloud: Vec::new(), winget: PathBuf::from("winget"), places: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Files,
    Folders,
    Cloud,
    Shortcuts,
    Register,
    Done,
}

impl Step {
    pub fn install_label(self) -> &'static str {
        match self {
            Step::Files => "Copying NoteSys",
            Step::Folders => "Creating your data folders",
            Step::Cloud => "Setting up cloud services",
            Step::Shortcuts => "Adding shortcuts",
            Step::Register => "Registering with Windows",
            Step::Done => "Finished",
        }
    }
    pub fn uninstall_label(self) -> &'static str {
        match self {
            Step::Shortcuts => "Removing shortcuts",
            Step::Register => "Unregistering from Windows",
            Step::Files => "Removing program files",
            Step::Folders => "Cleaning up",
            Step::Cloud => "Cleaning up",
            Step::Done => "Finished",
        }
    }
}

/// Check a folder the user typed or picked.
pub fn validate_dir(p: &Path) -> Result<(), String> {
    let s = p.to_string_lossy();
    if s.trim().is_empty() {
        return Err("Choose a folder.".into());
    }
    if !p.is_absolute() {
        return Err("Use a full path, such as C:\\Program Files\\NoteSys.".into());
    }
    if p.parent().is_none() {
        return Err("Pick a folder, not a whole drive.".into());
    }
    let name_part = s.split_once(':').map_or(s.as_ref(), |x| x.1);
    if name_part.chars().any(|c| matches!(c, '<' | '>' | '"' | '|' | '?' | '*')) {
        return Err("That folder name has characters Windows does not allow.".into());
    }
    if p.is_file() {
        return Err("That path is a file, not a folder.".into());
    }
    Ok(())
}

/// Turn a folder picked in a dialog into the install folder: add `NoteSys` unless it is already there.
pub fn dir_from_picked(picked: PathBuf) -> PathBuf {
    if picked.file_name().is_some_and(|n| n.eq_ignore_ascii_case(APP_NAME)) { picked } else { picked.join(APP_NAME) }
}

pub fn unpack(payload_gz: &[u8]) -> Result<Vec<u8>, String> {
    if payload_gz.is_empty() {
        return Err("This copy of Setup does not contain NoteSys. Build it with NOTESYS_EXE set.".into());
    }
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(payload_gz).read_to_end(&mut out).map_err(|e| format!("The installer is damaged ({e}). Download it again."))?;
    if out.is_empty() {
        return Err("The installer is damaged. Download it again.".into());
    }
    Ok(out)
}

fn unpack_bundle(bytes: &[u8]) -> Result<Vec<(&'static str, Vec<u8>)>, String> {
    if !bytes.starts_with(b"PK\x03\x04") {
        return Ok(vec![(EXE_NAME, unpack(bytes)?)]);
    }
    let damaged = |err: &dyn std::fmt::Display| {
        format!("The installer is damaged ({err}). Download it again.")
    };
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| damaged(&e))?;
    let mut files = Vec::new();
    for name in payload::RUNTIME_FILES.iter().copied()
        .chain([EXE_NAME])
    {
        let mut file = archive.by_name(name).map_err(|error| damaged(&error))?;
        let mut data = Vec::new();
        file.read_to_end(&mut data).map_err(|e| damaged(&e))?;
        if data.is_empty() {
            return Err(damaged(&format_args!("empty file {name}")));
        }
        files.push((name, data));
    }
    Ok(files)
}

fn remove_installed_file(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(io_msg("Could not remove", path, error)),
    }
}

fn io_msg(what: &str, path: &Path, e: std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::PermissionDenied => format!("{what} {}: access denied. Close NoteSys if it is open and run Setup as administrator.", path.display()),
        _ => format!("{what} {}: {e}", path.display()),
    }
}

/// Write a file by writing a sibling and renaming, so an interrupted install never leaves a
/// half-written program behind.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension(format!("{}.tmp", path.extension().unwrap_or_default().to_string_lossy()));
    fs::write(&tmp, bytes).map_err(|e| io_msg("Could not write", &tmp, e))?;
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(match e.kind() {
            std::io::ErrorKind::PermissionDenied => format!("{} is in use. Close NoteSys and try again.", path.display()),
            _ => io_msg("Could not replace", path, e),
        });
    }
    Ok(())
}

#[derive(serde::Serialize, serde::Deserialize)]
struct InstallRecord {
    version: String,
    install_dir: String,
    installed_unix: u64,
}

/// What the cloud step said, one line per service, for the last page of Setup.
pub const CLOUD_REPORT: &str = "cloud_setup.log";

/// winget's "this package is already installed" result (0x8A150061).
const WINGET_ALREADY_INSTALLED: i32 = 0x8A15_0061_u32 as i32;

/// Install a service's app with winget and wait for it.
fn winget_install(winget: &Path, s: Service) -> Result<(), String> {
    let mut cmd = std::process::Command::new(winget);
    cmd.args(s.winget_args()).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // no console window
    }
    match cmd.status() {
        Ok(st) if st.success() || st.code() == Some(WINGET_ALREADY_INSTALLED) => Ok(()),
        Ok(st) => Err(format!("winget stopped with code {}", st.code().map_or("?".into(), |c| format!("{c:#x}")))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err("winget was not found (install \"App Installer\" from the Microsoft Store)".into()),
        Err(e) => Err(format!("winget could not start: {e}")),
    }
}

/// For every service the user picked: install its app if it is missing, make a `NoteSys` folder in its
/// sync folder when that exists, and record the choice so NoteSys switches the service on as soon as
/// the app is signed in. One failing service never stops Setup; the lines say what happened.
pub fn setup_cloud(layout: &Layout, opts: &Options, progress: &mut dyn FnMut(Step, f32)) -> Vec<String> {
    let mut lines = Vec::new();
    if opts.cloud.is_empty() {
        progress(Step::Cloud, 1.0);
        return lines;
    }
    let places = opts.places.clone().unwrap_or_else(Where::real);
    let _ = fs::create_dir_all(&layout.local_data);
    let _ = fs::write(layout.local_data.join(CHOICES_FILE), choices_to_json(&opts.cloud));
    let n = opts.cloud.len() as f32;
    for (i, svc) in opts.cloud.iter().copied().enumerate() {
        progress(Step::Cloud, i as f32 / n);
        if !is_service_installed(svc, &places) {
            match winget_install(&opts.winget, svc) {
                Ok(()) => lines.push(format!("{}: installed. Open it and sign in.", svc.name())),
                Err(e) => {
                    lines.push(format!("{}: not installed ({e}). Install it yourself, then NoteSys picks it up.", svc.name()));
                    continue;
                }
            }
        }
        match svc.sync_folder(&places) {
            Some(folder) => {
                let target = notesys_folder(&folder);
                match fs::create_dir_all(&target) {
                    Ok(()) => lines.push(format!("{}: notes are saved to {}", svc.name(), target.display())),
                    Err(e) => lines.push(format!("{}: could not create {} ({e})", svc.name(), target.display())),
                }
            }
            None => lines.push(format!("{}: sign in to it once; NoteSys then starts saving there by itself.", svc.name())),
        }
    }
    progress(Step::Cloud, 1.0);
    lines
}

pub fn read_cloud_report(layout: &Layout) -> Vec<String> {
    fs::read_to_string(layout.local_data.join(CLOUD_REPORT)).map(|t| t.lines().filter(|l| !l.trim().is_empty()).map(str::to_string).collect()).unwrap_or_default()
}

pub fn install(layout: &Layout, opts: &Options, payload_gz: &[u8], progress: &mut dyn FnMut(Step, f32)) -> Result<(), String> {
    validate_dir(&layout.install_dir)?;
    let files = unpack_bundle(payload_gz)?;
    let program_size: u64 = files.iter().map(|(_, bytes)| bytes.len() as u64).sum();

    progress(Step::Files, 0.02);
    fs::create_dir_all(&layout.install_dir).map_err(|e| io_msg("Could not create", &layout.install_dir, e))?;
    // Write the program last so the runtime files are already available when it launches.
    for (name, bytes) in files.iter().filter(|(name, _)| *name != EXE_NAME) {
        write_atomic(&layout.install_dir.join(name), bytes)?;
    }
    for (name, bytes) in files.iter().filter(|(name, _)| *name == EXE_NAME) {
        write_atomic(&layout.install_dir.join(name), bytes)?;
    }
    progress(Step::Files, 0.6);
    // The uninstaller is this same program without the payload, copied next to the app.
    if let Some(me) = &opts.uninstaller_from
        && *me != layout.uninstaller()
    {
        let tmp = layout.uninstaller().with_extension("tmp");
        payload::copy_without_payload(me, &tmp).map_err(|e| io_msg("Could not write", &tmp, e))?;
        fs::rename(&tmp, layout.uninstaller()).map_err(|e| io_msg("Could not write", &layout.uninstaller(), e))?;
    }

    progress(Step::Folders, 0.0);
    for d in [layout.local_data.join("logs"), layout.local_data.join("cache"), layout.user_data.join("notebooks"), layout.user_data.join("profile")] {
        fs::create_dir_all(&d).map_err(|e| io_msg("Could not create", &d, e))?;
    }
    let record = InstallRecord {
        version: VERSION.into(),
        install_dir: layout.install_dir.to_string_lossy().into_owned(),
        installed_unix: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
    };
    if let Ok(json) = serde_json::to_vec_pretty(&record) {
        let _ = fs::write(layout.local_data.join("install.json"), json);
    }

    progress(Step::Cloud, 0.0);
    let report = setup_cloud(layout, opts, progress);
    let _ = fs::write(layout.local_data.join(CLOUD_REPORT), report.join("\n"));

    progress(Step::Shortcuts, 0.0);
    if opts.shell {
        if opts.start_menu
            && let Some(programs) = platform::start_menu_programs()
        {
            let dir = programs.join(APP_NAME);
            platform::make_shortcut(&dir.join("NoteSys.lnk"), &layout.exe(), &layout.install_dir, "NoteSys: notes, ink and study")?;
            platform::make_shortcut(&dir.join("Uninstall NoteSys.lnk"), &layout.uninstaller(), &layout.install_dir, "Remove NoteSys from this computer")?;
        }
        if opts.desktop
            && let Some(desktop) = platform::public_desktop()
        {
            platform::make_shortcut(&desktop.join("NoteSys.lnk"), &layout.exe(), &layout.install_dir, "NoteSys: notes, ink and study")?;
        }
    }

    progress(Step::Register, 0.0);
    if opts.shell {
        if opts.associate {
            platform::register_file_type(&layout.exe())?;
        }
        platform::register_uninstall(&platform::Registration {
            version: VERSION,
            install_dir: &layout.install_dir,
            exe: &layout.exe(),
            uninstaller: &layout.uninstaller(),
            size_kb: (program_size + fs::metadata(layout.uninstaller()).map_or(0, |meta| meta.len()))
                .div_ceil(1024) as u32,
        })?;
    }
    progress(Step::Done, 1.0);
    Ok(())
}

pub fn uninstall(layout: &Layout, opts: &Options, progress: &mut dyn FnMut(Step, f32)) -> Result<(), String> {
    progress(Step::Shortcuts, 0.0);
    if opts.shell {
        if let Some(programs) = platform::start_menu_programs() {
            let _ = fs::remove_dir_all(programs.join(APP_NAME));
        }
        if let Some(desktop) = platform::public_desktop() {
            let _ = fs::remove_file(desktop.join("NoteSys.lnk"));
        }
    }
    progress(Step::Register, 0.0);
    if opts.shell {
        platform::unregister_file_type();
        platform::unregister_uninstall();
    }

    progress(Step::Files, 0.0);
    let exe = layout.exe();
    if exe.exists() {
        fs::remove_file(&exe).map_err(|e| match e.kind() {
            std::io::ErrorKind::PermissionDenied => "NoteSys is still running. Close it and try again.".to_string(),
            _ => io_msg("Could not remove", &exe, e),
        })?;
    }
    for name in payload::RUNTIME_FILES.iter() {
        remove_installed_file(&layout.install_dir.join(name))?;
    }
    progress(Step::Folders, 0.0);
    // Only what Setup created: never sweep a whole folder the user may have put other things in.
    for f in ["install.json", CHOICES_FILE, CLOUD_REPORT] {
        let _ = fs::remove_file(layout.local_data.join(f));
    }
    for d in ["logs", "cache"] {
        let _ = fs::remove_dir_all(layout.local_data.join(d));
    }
    let _ = fs::remove_dir(&layout.local_data);
    if opts.delete_user_data {
        // Refuse anything that is not clearly a NoteSys folder.
        let named = layout.user_data.file_name().is_some_and(|n| n.eq_ignore_ascii_case(APP_NAME));
        if named && layout.user_data.parent().is_some() {
            fs::remove_dir_all(&layout.user_data).map_err(|e| io_msg("Could not remove", &layout.user_data, e))?;
        }
    }
    let me = std::env::current_exe().ok();
    let up = layout.uninstaller();
    if me.as_deref() == Some(up.as_path()) {
        platform::delete_self_later(&up, &layout.install_dir);
    } else {
        let _ = fs::remove_file(&up);
        let _ = fs::remove_dir(&layout.install_dir);
    }
    progress(Step::Done, 1.0);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn payload(bytes: &[u8]) -> Vec<u8> {
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(bytes).unwrap();
        gz.finish().unwrap()
    }

    fn layout(root: &Path) -> Layout {
        Layout { install_dir: root.join("Program Files").join("NoteSys"), local_data: root.join("Local").join("NoteSys"), user_data: root.join("Documents").join("NoteSys") }
    }

    fn quiet() -> Options {
        Options { shell: false, uninstaller_from: None, ..Options::default() }
    }

    /// A stand-in for winget: records its arguments and "installs" by creating the service's folder.
    #[cfg(unix)]
    fn fake_winget(root: &Path, make_folder: Option<&Path>, exit: i32) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let p = root.join("winget");
        let mkdir = make_folder.map(|f| format!("mkdir -p \"{}\"\n", f.display())).unwrap_or_default();
        fs::write(&p, format!("#!/bin/sh\necho \"$@\" >> \"{}\"\n{mkdir}exit {exit}\n", root.join("winget.log").display())).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    #[cfg(unix)]
    #[test]
    fn picked_cloud_services_are_installed_with_winget_and_get_a_notesys_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let l = layout(tmp.path());
        let home = tmp.path().join("home");
        fs::create_dir_all(home.join("OneDrive")).unwrap(); // already on this PC
        let places = Where { home: home.clone(), ..Where::default() };
        let mut o = quiet();
        o.cloud = vec![Service::OneDrive, Service::Dropbox];
        o.places = Some(places);
        // Dropbox is missing: winget "installs" it (creates its folder), OneDrive is left alone.
        o.winget = fake_winget(tmp.path(), Some(&home.join("Dropbox")), 0);
        install(&l, &o, &payload(b"exe"), &mut |_, _| {}).unwrap();
        let log = fs::read_to_string(tmp.path().join("winget.log")).unwrap();
        assert_eq!(log.lines().count(), 1, "{log}");
        assert!(log.contains("install --id Dropbox.Dropbox -e --source winget --silent --accept-package-agreements --accept-source-agreements"), "{log}");
        assert!(home.join("OneDrive/NoteSys").is_dir() && home.join("Dropbox/NoteSys").is_dir());
        let choices = fs::read_to_string(l.local_data.join(CHOICES_FILE)).unwrap();
        assert_eq!(crate::services::choices_from_json(&choices), vec![Service::OneDrive, Service::Dropbox]);
        let report = read_cloud_report(&l);
        assert_eq!(report.len(), 3, "{report:?}");
        assert!(report[1].starts_with("Dropbox: installed"));
        assert!(report[0].starts_with("OneDrive: notes are saved to"));
        // Uninstalling removes the files Setup wrote but not the notes folders in the cloud.
        uninstall(&l, &quiet(), &mut |_, _| {}).unwrap();
        assert!(!l.local_data.join(CHOICES_FILE).exists() && !l.local_data.join(CLOUD_REPORT).exists());
        assert!(home.join("Dropbox/NoteSys").is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn a_failing_winget_or_an_unsigned_app_does_not_fail_setup() {
        let tmp = tempfile::tempdir().unwrap();
        let l = layout(tmp.path());
        let home = tmp.path().join("home");
        fs::create_dir_all(&home).unwrap();
        let mut o = quiet();
        o.cloud = vec![Service::ProtonDrive, Service::GoogleDrive, Service::ICloud];
        o.places = Some(Where { home: home.clone(), ..Where::default() });
        o.winget = fake_winget(tmp.path(), None, 1);
        install(&l, &o, &payload(b"exe"), &mut |_, _| {}).unwrap();
        let report = read_cloud_report(&l);
        assert_eq!(report.len(), 3);
        assert!(report.iter().all(|r| r.contains("not installed")), "{report:?}");
        assert!(!home.join("Proton Drive").exists());
        // The choice is still recorded, so NoteSys switches it on once the user installs and signs in.
        assert_eq!(crate::services::choices_from_json(&fs::read_to_string(l.local_data.join(CHOICES_FILE)).unwrap()).len(), 3);

        // Any other non-zero exit is reported as a failure (winget's own "already installed" code cannot be
        // produced by a shell script, which only exits 0..255).
        let mut o2 = quiet();
        o2.cloud = vec![Service::Dropbox];
        o2.places = o.places.clone();
        o2.winget = fake_winget(tmp.path(), None, WINGET_ALREADY_INSTALLED & 0xff);
        install(&l, &o2, &payload(b"exe"), &mut |_, _| {}).unwrap();
        assert!(read_cloud_report(&l)[0].contains("not installed"), "an exit code that is not winget's own already-installed code is a failure");
        let missing = Options { winget: tmp.path().join("no-such-winget"), cloud: vec![Service::Dropbox], places: o.places.clone(), ..quiet() };
        install(&l, &missing, &payload(b"exe"), &mut |_, _| {}).unwrap();
        assert!(read_cloud_report(&l)[0].contains("winget was not found"));
    }

    #[test]
    fn no_cloud_choice_writes_nothing_and_reports_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let l = layout(tmp.path());
        install(&l, &quiet(), &payload(b"exe"), &mut |_, _| {}).unwrap();
        assert!(!l.local_data.join(CHOICES_FILE).exists());
        assert!(read_cloud_report(&l).is_empty());
    }

    #[test]
    fn install_puts_the_program_and_the_data_folders_in_place() {
        let tmp = tempfile::tempdir().unwrap();
        let l = layout(tmp.path());
        let mut steps = Vec::new();
        install(&l, &quiet(), &payload(b"MZ-fake-exe"), &mut |s, _| steps.push(s)).unwrap();
        assert_eq!(fs::read(l.exe()).unwrap(), b"MZ-fake-exe");
        assert!(l.user_data.join("notebooks").is_dir() && l.user_data.join("profile").is_dir());
        assert!(l.local_data.join("logs").is_dir() && l.local_data.join("install.json").is_file());
        assert_eq!(steps.last(), Some(&Step::Done));
        assert!(steps.contains(&Step::Files) && steps.contains(&Step::Folders));
    }

    #[test]
    fn runtime_files_are_installed_and_removed_with_the_app() {
        let tmp = tempfile::tempdir().unwrap();
        let layout = layout(tmp.path());
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for name in payload::RUNTIME_FILES.iter().copied().chain([EXE_NAME]) {
            archive.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            archive.write_all(name.as_bytes()).unwrap();
        }
        let bundle = archive.finish().unwrap().into_inner();
        install(&layout, &quiet(), &bundle, &mut |_, _| {}).unwrap();
        for name in payload::RUNTIME_FILES.iter().copied().chain([EXE_NAME]) {
            assert_eq!(fs::read(layout.install_dir.join(name)).unwrap(), name.as_bytes());
        }
        uninstall(&layout, &quiet(), &mut |_, _| {}).unwrap();
        assert!(!layout.install_dir.exists());
    }

    #[test]
    fn the_uninstaller_is_the_setup_program_without_its_payload() {
        let tmp = tempfile::tempdir().unwrap();
        let l = layout(tmp.path());
        let setup = tmp.path().join("NoteSys-Setup.exe");
        fs::write(&setup, payload::append(b"setup-program", &payload(b"the-app"))).unwrap();
        let opts = Options { uninstaller_from: Some(setup.clone()), ..quiet() };
        install(&l, &opts, &payload(b"the-app"), &mut |_, _| {}).unwrap();
        assert_eq!(fs::read(l.uninstaller()).unwrap(), b"setup-program");
        assert!(payload::read_payload(&l.uninstaller()).unwrap().is_none());
        assert!(fs::metadata(l.uninstaller()).unwrap().len() < fs::metadata(&setup).unwrap().len());
    }

    #[test]
    fn reinstalling_updates_the_program_and_keeps_the_users_notebooks() {
        let tmp = tempfile::tempdir().unwrap();
        let l = layout(tmp.path());
        install(&l, &quiet(), &payload(b"v1"), &mut |_, _| {}).unwrap();
        fs::write(l.user_data.join("notebooks").join("mine.notes"), b"my notes").unwrap();
        install(&l, &quiet(), &payload(b"v2"), &mut |_, _| {}).unwrap();
        assert_eq!(fs::read(l.exe()).unwrap(), b"v2");
        assert_eq!(fs::read(l.user_data.join("notebooks").join("mine.notes")).unwrap(), b"my notes");
    }

    #[test]
    fn uninstall_keeps_the_users_data_unless_asked() {
        let tmp = tempfile::tempdir().unwrap();
        let l = layout(tmp.path());
        install(&l, &quiet(), &payload(b"exe"), &mut |_, _| {}).unwrap();
        fs::write(l.user_data.join("notebooks").join("mine.notes"), b"x").unwrap();
        fs::write(l.install_dir.join("readme-from-user.txt"), b"keep").unwrap();
        uninstall(&l, &quiet(), &mut |_, _| {}).unwrap();
        assert!(!l.exe().exists(), "the program is removed");
        assert!(l.user_data.join("notebooks").join("mine.notes").exists(), "notebooks stay");
        assert!(l.install_dir.join("readme-from-user.txt").exists(), "unknown files are never swept");
        assert!(!l.local_data.exists(), "setup's own cache folder is cleaned up");

        install(&l, &quiet(), &payload(b"exe"), &mut |_, _| {}).unwrap();
        uninstall(&l, &Options { delete_user_data: true, ..quiet() }, &mut |_, _| {}).unwrap();
        assert!(!l.user_data.exists(), "deleted on request");
    }

    #[test]
    fn user_data_outside_a_notesys_folder_is_never_deleted() {
        let tmp = tempfile::tempdir().unwrap();
        let mut l = layout(tmp.path());
        l.user_data = tmp.path().join("Documents");
        fs::create_dir_all(&l.user_data).unwrap();
        fs::write(l.user_data.join("thesis.docx"), b"important").unwrap();
        install(&l, &quiet(), &payload(b"exe"), &mut |_, _| {}).unwrap();
        uninstall(&l, &Options { delete_user_data: true, ..quiet() }, &mut |_, _| {}).unwrap();
        assert!(l.user_data.join("thesis.docx").exists());
    }

    #[test]
    fn a_missing_or_damaged_payload_is_reported_not_installed() {
        let tmp = tempfile::tempdir().unwrap();
        let l = layout(tmp.path());
        assert!(install(&l, &quiet(), &[], &mut |_, _| {}).unwrap_err().contains("NOTESYS_EXE"));
        assert!(install(&l, &quiet(), b"not gzip", &mut |_, _| {}).unwrap_err().contains("damaged"));
        assert!(!l.install_dir.exists(), "nothing is created when the payload is bad");
    }

    #[test]
    fn folders_are_checked_before_anything_is_written() {
        assert!(validate_dir(Path::new("")).is_err());
        assert!(validate_dir(Path::new("relative/path")).is_err());
        let root = if cfg!(windows) { Path::new(r"C:\") } else { Path::new("/") };
        let valid_sample = if cfg!(windows) { Path::new(r"C:\opt\NoteSys") } else { Path::new("/opt/NoteSys") };
        assert!(validate_dir(root).is_err());
        assert!(validate_dir(valid_sample).is_ok());
        assert_eq!(dir_from_picked(PathBuf::from("/opt")), PathBuf::from("/opt/NoteSys"));
        assert_eq!(dir_from_picked(PathBuf::from("/opt/notesys")), PathBuf::from("/opt/notesys"));
    }
}
