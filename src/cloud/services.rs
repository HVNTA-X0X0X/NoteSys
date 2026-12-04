//! The cloud services whose desktop apps keep a folder in step with the cloud (iCloud, Google Drive,
//! OneDrive, Dropbox, Proton Drive): what they are called, how Setup installs them with `winget`,
//! and where their folder is on this computer.
//!
//! Standard library only: the installer (`notesys-setup`) includes this very file, so Setup and the
//! program agree on the list.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Service {
    ICloud,
    GoogleDrive,
    OneDrive,
    Dropbox,
    ProtonDrive,
}

/// Where to look: the user's home folder, `%LOCALAPPDATA%`, `%APPDATA%` and environment variables.
/// A struct (not globals) so tests can point it at a temporary folder.
#[derive(Debug, Clone, Default)]
pub struct Where {
    pub home: PathBuf,
    pub local_app_data: Option<PathBuf>,
    pub app_data: Option<PathBuf>,
    pub env: Vec<(String, String)>,
    /// Also try `X:\My Drive` for every drive letter (Google Drive's default on Windows).
    pub scan_drive_letters: bool,
}

impl Where {
    pub fn real() -> Where {
        let var = |k: &str| std::env::var_os(k).map(PathBuf::from);
        let home = var("USERPROFILE").or_else(|| var("HOME")).unwrap_or_default();
        let env = ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"]
            .iter()
            .filter_map(|k| std::env::var(k).ok().map(|v| (k.to_string(), v)))
            .collect();
        Where { home, local_app_data: var("LOCALAPPDATA"), app_data: var("APPDATA"), env, scan_drive_letters: cfg!(windows) }
    }
    fn env(&self, k: &str) -> Option<PathBuf> {
        self.env.iter().find(|(n, v)| n == k && !v.is_empty()).map(|(_, v)| PathBuf::from(v))
    }
}

impl Service {
    pub const ALL: [Service; 5] = [Service::ICloud, Service::GoogleDrive, Service::OneDrive, Service::Dropbox, Service::ProtonDrive];

    pub fn id(self) -> &'static str {
        match self {
            Service::ICloud => "icloud",
            Service::GoogleDrive => "google",
            Service::OneDrive => "onedrive",
            Service::Dropbox => "dropbox",
            Service::ProtonDrive => "proton",
        }
    }
    pub fn from_id(id: &str) -> Option<Service> {
        Service::ALL.into_iter().find(|s| s.id() == id)
    }
    pub fn name(self) -> &'static str {
        match self {
            Service::ICloud => "iCloud Drive",
            Service::GoogleDrive => "Google Drive",
            Service::OneDrive => "OneDrive",
            Service::Dropbox => "Dropbox",
            Service::ProtonDrive => "Proton Drive",
        }
    }
    /// The package for `winget install`, and the source it comes from.
    pub fn winget(self) -> (&'static str, &'static str) {
        match self {
            // iCloud for Windows is only distributed through the Microsoft Store.
            Service::ICloud => ("9PKTQ5699M62", "msstore"),
            Service::GoogleDrive => ("Google.GoogleDrive", "winget"),
            Service::OneDrive => ("Microsoft.OneDrive", "winget"),
            Service::Dropbox => ("Dropbox.Dropbox", "winget"),
            Service::ProtonDrive => ("Proton.ProtonDrive", "winget"),
        }
    }
    /// The arguments for winget (after the program name).
    pub fn winget_args(self) -> Vec<String> {
        let (id, source) = self.winget();
        ["install", "--id", id, "-e", "--source", source, "--silent", "--accept-package-agreements", "--accept-source-agreements"].iter().map(|s| s.to_string()).collect()
    }

    /// The folder the service's own app syncs, if it exists on this computer.
    pub fn sync_folder(self, w: &Where) -> Option<PathBuf> {
        let dir = |p: PathBuf| if p.is_dir() { Some(p) } else { None };
        match self {
            Service::ICloud => [w.home.join("iCloudDrive"), w.home.join("Library/Mobile Documents/com~apple~CloudDocs")].into_iter().find_map(dir),
            Service::OneDrive => ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"].iter().filter_map(|k| w.env(k)).chain([w.home.join("OneDrive")]).find_map(dir),
            Service::Dropbox => {
                // Dropbox writes the folder it uses into info.json.
                for base in [&w.local_app_data, &w.app_data].into_iter().flatten() {
                    if let Ok(text) = std::fs::read_to_string(base.join("Dropbox").join("info.json"))
                        && let Some(p) = dropbox_path(&text)
                        && p.is_dir()
                    {
                        return Some(p);
                    }
                }
                dir(w.home.join("Dropbox"))
            }
            Service::GoogleDrive => {
                let mut cands = vec![w.home.join("My Drive"), w.home.join("Google Drive"), w.home.join("Google Drive").join("My Drive")];
                if w.scan_drive_letters {
                    cands.extend(('D'..='Z').map(|c| PathBuf::from(format!("{c}:\\My Drive"))));
                }
                cands.into_iter().find_map(dir)
            }
            Service::ProtonDrive => [w.home.join("Proton Drive"), w.home.join("ProtonDrive")].into_iter().find_map(dir),
        }
    }
}

fn dropbox_path(json: &str) -> Option<PathBuf> {
    // {"personal": {"path": "C:\\Users\\me\\Dropbox", ...}, "business": {...}}: the first "path".
    let i = json.find("\"path\"")?;
    let rest = json[i + 6..].trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(PathBuf::from(out)),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    out.push(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32)?);
                }
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
    None
}

/// The folder NoteSys keeps its notebooks in inside a service's sync folder: `<sync folder>\NoteSys`.
pub fn notesys_folder(sync_folder: &Path) -> PathBuf {
    sync_folder.join("NoteSys")
}

/// What Setup records and the program reads: which services the user picked.
pub const CHOICES_FILE: &str = "install_choices.json";

pub fn choices_from_json(text: &str) -> Vec<Service> {
    let mut out = Vec::new();
    if let Some(i) = text.find('[')
        && let Some(j) = text[i..].find(']')
    {
        for part in text[i + 1..i + j].split(',') {
            if let Some(s) = Service::from_id(part.trim().trim_matches('"'))
                && !out.contains(&s)
            {
                out.push(s);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(root: &Path) -> Where {
        Where { home: root.to_path_buf(), ..Where::default() }
    }

    #[test]
    fn ids_round_trip_and_winget_commands_are_complete() {
        for s in Service::ALL {
            assert_eq!(Service::from_id(s.id()), Some(s));
            let a = s.winget_args();
            assert_eq!(a[0], "install");
            assert!(a.contains(&"--silent".to_string()) && a.contains(&"--accept-package-agreements".to_string()));
            assert!(a.contains(&s.winget().0.to_string()));
        }
        assert_eq!(Service::ICloud.winget(), ("9PKTQ5699M62", "msstore"));
    }

    #[test]
    fn folders_are_found_where_each_app_puts_them() {
        let t = std::env::temp_dir().join(format!("ns-svc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let home = t.join("u");
        std::fs::create_dir_all(&home).unwrap();
        let mut x = w(&home);
        for s in Service::ALL {
            assert!(s.sync_folder(&x).is_none(), "{s:?}");
        }
        for d in ["iCloudDrive", "My Drive", "OneDrive", "Dropbox", "Proton Drive"] {
            std::fs::create_dir_all(home.join(d)).unwrap();
        }
        assert_eq!(Service::ICloud.sync_folder(&x), Some(home.join("iCloudDrive")));
        assert_eq!(Service::GoogleDrive.sync_folder(&x), Some(home.join("My Drive")));
        assert_eq!(Service::OneDrive.sync_folder(&x), Some(home.join("OneDrive")));
        assert_eq!(Service::Dropbox.sync_folder(&x), Some(home.join("Dropbox")));
        assert_eq!(Service::ProtonDrive.sync_folder(&x), Some(home.join("Proton Drive")));
        // OneDrive's own variable wins, and Dropbox's info.json names a moved folder.
        let moved = t.join("work onedrive");
        std::fs::create_dir_all(&moved).unwrap();
        x.env.push(("OneDrive".into(), moved.to_string_lossy().into_owned()));
        assert_eq!(Service::OneDrive.sync_folder(&x), Some(moved));
        let other = t.join("D\u{e9}pot");
        std::fs::create_dir_all(&other).unwrap();
        let la = t.join("local");
        std::fs::create_dir_all(la.join("Dropbox")).unwrap();
        let esc = other.to_string_lossy().replace('\\', "\\\\").replace('\u{e9}', "\\u00e9");
        std::fs::write(la.join("Dropbox/info.json"), format!("{{\"personal\": {{\"path\": \"{esc}\", \"host\": 1}}}}")).unwrap();
        x.local_app_data = Some(la);
        assert_eq!(Service::Dropbox.sync_folder(&x), Some(other));
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn the_choices_file_survives_a_round_trip_and_ignores_junk() {
        assert_eq!(choices_from_json("{\"services\":[\"onedrive\",\"proton\"]}"), vec![Service::OneDrive, Service::ProtonDrive]);
        assert_eq!(choices_from_json("{\"services\":[]}"), vec![]);
        assert_eq!(choices_from_json("{\"services\":[\"dropbox\",\"nope\",\"dropbox\"]}"), vec![Service::Dropbox]);
        assert_eq!(choices_from_json("garbage"), vec![]);
        assert_eq!(notesys_folder(Path::new("/x")), Path::new("/x/NoteSys"));
    }
}
