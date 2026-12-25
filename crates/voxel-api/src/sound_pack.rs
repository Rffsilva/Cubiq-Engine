//! The Cubiq sound library: about 11,000 real CC0 and CC-BY recordings,
//! indexed and labelled, kept in their own repository and installed on
//! this machine with one call (`sound_library {"install": true}` or
//! `cubiq sound-install`). Once installed, every game reaches it (the
//! "installed" library) unless its sound_library.toml says
//! `installed = false`.
//!
//! The download is the repository's archive at a pinned commit, unpacked
//! with the system's `tar` (macOS, Windows 10 and Linux all have it) into
//! `~/.voxel/sounds/cubiq-sounds`.

use std::path::{Path, PathBuf};
use std::process::Command;

use schemars::JsonSchema;
use serde::Serialize;

/// Where the library lives.
pub const PACK_REPO: &str = "Rffsilva/Cubiq-Sounds";
/// The commit installed by default: the library this engine was tested
/// with (10,968 recordings, 179 of 321 on the words-to-sound benchmark).
/// `--ref main` or `install_ref` takes the newest instead.
pub const PACK_REF: &str = "2469a4d5a88e27a1af11985db898505e5500c1c5";
/// Overrides the folder the library is installed into and read from.
pub const PACK_DIR_ENV: &str = "CUBIQ_SOUND_PACK_DIR";
/// Overrides the archive address (a URL, or a local .tar.gz path).
pub const PACK_URL_ENV: &str = "CUBIQ_SOUND_PACK_URL";

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// The installed library's folder (it may not exist yet).
pub fn installed_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os(PACK_DIR_ENV).filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(d));
    }
    home().map(|h| h.join(".voxel").join("sounds").join("cubiq-sounds"))
}

/// The installed library's folder, when it is there and has its index.
pub fn installed() -> Option<PathBuf> {
    installed_dir().filter(|d| d.join(voxel_audio::library::INDEX_FILE).is_file())
}

/// The archive address for a ref.
pub fn pack_url(git_ref: &str) -> String {
    std::env::var(PACK_URL_ENV)
        .ok()
        .filter(|u| !u.trim().is_empty())
        .unwrap_or_else(|| format!("https://codeload.github.com/{PACK_REPO}/tar.gz/{git_ref}"))
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct InstallReport {
    pub folder: String,
    /// The archive it came from.
    pub from: String,
    pub recordings: usize,
    pub licences: std::collections::BTreeMap<String, usize>,
    pub notes: Vec<String>,
}

fn run(cmd: &mut Command, what: &str) -> Result<(), String> {
    let out = cmd.output().map_err(|e| format!("cannot run {what}: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!("{what} failed: {}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}

/// The folder inside `dir` (or `dir` itself) that holds an index.
fn find_index_folder(dir: &Path) -> Option<PathBuf> {
    if dir.join(voxel_audio::library::INDEX_FILE).is_file() {
        return Some(dir.to_path_buf());
    }
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.is_dir() && p.join(voxel_audio::library::INDEX_FILE).is_file())
}

/// Download and unpack the library (replacing an older copy only once
/// the new one is complete).
pub fn install(git_ref: Option<&str>) -> Result<InstallReport, String> {
    let dest = installed_dir().ok_or("no home folder (HOME or USERPROFILE) to install the sound library into")?;
    install_into(&dest, pack_url(git_ref.unwrap_or(PACK_REF)))
}

/// Install from `url` (an address or a local .tar.gz) into `dest`.
pub fn install_into(dest: &Path, url: String) -> Result<InstallReport, String> {
    let dest = dest.to_path_buf();
    let parent = dest.parent().ok_or("the install folder has no parent")?.to_path_buf();
    std::fs::create_dir_all(&parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    let work = parent.join(format!(".install-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
    let result = (|| {
        let archive = if Path::new(&url).is_file() {
            PathBuf::from(&url)
        } else {
            let a = work.join("pack.tar.gz");
            run(
                Command::new("curl")
                    .args(["-fL", "--retry", "5", "--retry-delay", "3", "-sS", "-o"])
                    .arg(&a)
                    .arg(&url),
                "curl (downloading the sound library)",
            )?;
            a
        };
        let unpack = work.join("unpack");
        std::fs::create_dir_all(&unpack).map_err(|e| e.to_string())?;
        run(
            Command::new("tar").arg("-xzf").arg(&archive).arg("-C").arg(&unpack),
            "tar (unpacking the sound library)",
        )?;
        let got = find_index_folder(&unpack).ok_or("the download has no cubiq-sounds.tsv: is the address right?")?;
        voxel_audio::library::Library::open(&got)?;
        let old = work.join("old");
        let had_old = dest.exists();
        if had_old {
            std::fs::rename(&dest, &old).map_err(|e| format!("cannot move the old library aside: {e}"))?;
        }
        if let Err(e) = std::fs::rename(&got, &dest) {
            if had_old {
                let _ = std::fs::rename(&old, &dest);
            }
            return Err(format!("cannot put the library in {}: {e}", dest.display()));
        }
        Ok::<(), String>(())
    })();
    let _ = std::fs::remove_dir_all(&work);
    result?;
    let lib = voxel_audio::library::Library::open(&dest)?;
    let mut licences = std::collections::BTreeMap::new();
    for e in &lib.entries {
        *licences.entry(e.licence.clone()).or_insert(0) += 1;
    }
    Ok(InstallReport {
        folder: dest.display().to_string(),
        from: url,
        recordings: lib.entries.len(),
        licences,
        notes: vec![
            "every game on this machine now reaches it as the \"installed\" library (sound_library {} lists it); sound_design and sound_find use it".into(),
            "CC-BY recordings a sound uses are credited in the game's CREDITS.md automatically".into(),
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(dir: &Path, rows: usize) -> PathBuf {
        let top = dir.join("src").join("Cubiq-Sounds-test");
        std::fs::create_dir_all(top.join("a")).unwrap();
        let mut tsv = String::from("id\tpath\tlicence\tauthor\tsource\tseconds\ttags\n");
        for i in 0..rows {
            let spec = hound::WavSpec {
                channels: 1,
                sample_rate: 16000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            };
            let mut w = hound::WavWriter::create(top.join(format!("a/s{i}.wav")), spec).unwrap();
            for n in 0..1600 {
                w.write_sample(((n as f32 * 0.3).sin() * 8000.0) as i16).unwrap();
            }
            w.finalize().unwrap();
            tsv.push_str(&format!("a/s{i}\ta/s{i}.wav\tCC0-1.0\tme\ttest\t0.1\ttone\n"));
        }
        std::fs::write(top.join(voxel_audio::library::INDEX_FILE), tsv).unwrap();
        let tgz = dir.join(format!("p{rows}.tar.gz"));
        let ok = Command::new("tar")
            .arg("-czf")
            .arg(&tgz)
            .arg("-C")
            .arg(dir.join("src"))
            .arg("Cubiq-Sounds-test")
            .status()
            .unwrap();
        assert!(ok.success());
        std::fs::remove_dir_all(dir.join("src")).unwrap();
        tgz
    }

    #[test]
    fn installs_and_replaces_a_local_pack() {
        let dir = std::env::temp_dir().join(format!("cubiq-pack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("sounds").join("cubiq-sounds");
        let r = install_into(&dest, pack(&dir, 2).display().to_string()).unwrap();
        assert_eq!(r.recordings, 2);
        assert_eq!(r.licences.get("CC0-1.0"), Some(&2));
        assert!(dest.join(voxel_audio::library::INDEX_FILE).is_file());
        let r = install_into(&dest, pack(&dir, 3).display().to_string()).unwrap();
        assert_eq!(r.recordings, 3);
        let bad = dir.join("bad.tar.gz");
        std::fs::write(&bad, b"not a tarball").unwrap();
        assert!(install_into(&dest, bad.display().to_string()).is_err());
        assert_eq!(
            voxel_audio::library::Library::open(&dest).unwrap().entries.len(),
            3,
            "a failed install keeps the old library"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
