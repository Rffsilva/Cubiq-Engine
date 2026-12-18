//! Signing a packaged Mac app with an Apple Developer ID, and having Apple
//! notarize it, so players' Macs open it without the "unidentified
//! developer" warning.
//!
//! Nothing secret passes through here: the certificate stays in the login
//! keychain, and so do the notarization credentials, saved once under a
//! profile name with `xcrun notarytool store-credentials voxel-notary`.

use std::path::Path;
use std::process::Command;

/// The notarytool keychain profile used when `--notarize` is not given.
pub const DEFAULT_PROFILE: &str = "voxel-notary";
const KIND: &str = "Developer ID Application: ";

/// How to sign a Mac app.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Signing {
    /// With the Developer ID in the keychain if there is one, else ad hoc.
    #[default]
    Auto,
    /// With this identity: a name, part of one, or its SHA-1.
    Identity(String),
    /// Ad hoc only: fine on this Mac, other Macs warn.
    AdHoc,
}

/// Whether to have Apple check the app.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Notarizing {
    /// With `DEFAULT_PROFILE`, when the app has a Developer ID signature.
    /// A failure is a note, not an error.
    #[default]
    Auto,
    /// With this keychain profile; a failure is an error.
    Profile(String),
    Off,
}

/// How far an app got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trust {
    /// Not signed with a Developer ID: other Macs warn.
    Local,
    /// Signed with a Developer ID, not notarized: other Macs still warn.
    Signed,
    /// Signed, notarized and stapled: other Macs open it.
    Notarized,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Identity {
    sha1: String,
    name: String,
}

/// The Developer ID Application identities in the output of
/// `security find-identity -v -p codesigning`.
fn parse_identities(text: &str) -> Vec<Identity> {
    text.lines()
        .filter_map(|l| {
            let (_, rest) = l.trim().split_once(") ")?;
            let (sha1, name) = rest.split_once(' ')?;
            let name = name.trim().strip_prefix('"')?.split('"').next()?;
            (name.starts_with(KIND) && sha1.len() == 40).then(|| Identity {
                sha1: sha1.into(),
                name: name.into(),
            })
        })
        .collect()
}

/// Run a command; its stdout, or an error with what it printed.
fn run(cmd: &mut Command) -> Result<String, String> {
    let prog = cmd.get_program().to_string_lossy().to_string();
    let out = cmd.output().map_err(|e| format!("cannot run {prog}: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    if out.status.success() {
        Ok(stdout)
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr);
        Err(format!("{prog} failed: {}", format!("{}\n{}", stderr.trim(), stdout.trim()).trim()))
    }
}

/// Sign `app` (and notarize it, if it can be) the way the options say.
/// `scratch` is a folder for the upload.
pub fn sign_app(app: &Path, signing: &Signing, notarizing: &Notarizing, scratch: &Path, notes: &mut Vec<String>) -> Result<Trust, String> {
    let identity = match signing {
        Signing::AdHoc => None,
        Signing::Identity(i) => Some(Identity {
            sha1: i.clone(),
            name: i.clone(),
        }),
        Signing::Auto => {
            let text = run(Command::new("security").args(["find-identity", "-v", "-p", "codesigning"])).unwrap_or_default();
            parse_identities(&text).into_iter().next()
        }
    };
    let Some(identity) = identity else {
        if let Notarizing::Profile(_) = notarizing {
            return Err(format!(
                "notarizing needs a \"{}\" certificate in this Mac's keychain, and there is none to use. See docs/shipping.md",
                KIND.trim_end_matches(": ")
            ));
        }
        match run(Command::new("codesign").args(["--force", "--sign", "-"]).arg(app)) {
            Ok(_) => notes.push("signed ad hoc (fine on this Mac; other Macs still warn)".into()),
            Err(e) => notes.push(format!("not signed: {e}")),
        }
        return Ok(Trust::Local);
    };

    // Apple notarizes only apps with the hardened runtime and a secure
    // timestamp. The bundle holds one program, so signing the bundle is all.
    run(Command::new("codesign")
        .args(["--force", "--options", "runtime", "--timestamp", "--sign", &identity.sha1])
        .arg(app))?;
    run(Command::new("codesign").args(["--verify", "--strict"]).arg(app))?;
    notes.push(format!("signed with {}", identity.name));

    let profile = match notarizing {
        Notarizing::Off => return Ok(Trust::Signed),
        Notarizing::Auto => DEFAULT_PROFILE,
        Notarizing::Profile(p) => p,
    };
    println!("Sending the app to Apple to be checked (usually a few minutes)...");
    match notarize(app, profile, scratch) {
        Ok(()) => {
            notes.push("notarized by Apple".into());
            Ok(Trust::Notarized)
        }
        Err(e) if *notarizing == Notarizing::Auto => {
            notes.push(format!("not notarized: {e}"));
            Ok(Trust::Signed)
        }
        Err(e) => Err(format!("not notarized: {e}")),
    }
}

/// The submission's id and status in notarytool's JSON.
fn parse_submission(json: &str) -> Option<(String, String)> {
    let v: serde_json::Value = serde_json::from_str(json.trim()).ok()?;
    Some((v.get("id")?.as_str()?.into(), v.get("status")?.as_str()?.into()))
}

/// The submission's id, when notarytool stopped waiting for it.
fn timed_out(json: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(json.trim()).ok()?;
    let waiting = v.get("message")?.as_str()?.starts_with("Timeout") && v.get("status").is_none();
    waiting.then(|| v.get("id")?.as_str().map(String::from)).flatten()
}

fn notarize(app: &Path, profile: &str, scratch: &Path) -> Result<(), String> {
    let upload = scratch.join(format!(".notarize-{}.zip", std::process::id()));
    let r = (|| {
        run(Command::new("ditto").args(["-c", "-k", "--keepParent"]).arg(app).arg(&upload))?;
        let out = Command::new("xcrun")
            .args(["notarytool", "submit"])
            .arg(&upload)
            .args([
                "--keychain-profile",
                profile,
                "--wait",
                "--timeout",
                "30m",
                "--output-format",
                "json",
            ])
            .output()
            .map_err(|e| format!("cannot run xcrun notarytool: {e}"))?;
        if let Some(id) = timed_out(&String::from_utf8_lossy(&out.stdout)) {
            // Do not send it again: Apple goes on with this one.
            return Err(format!(
                "Apple has not finished checking the app (a first check for a new account can take days). Do not package it again; see how it goes with\n    xcrun notarytool info {id} --keychain-profile {profile}\n  and once that says Accepted, attach the approval and zip the app again:\n    xcrun stapler staple \"{}\"",
                app.display()
            ));
        }
        // A rejected app can still exit 0, so the status decides.
        let Some((id, status)) = parse_submission(&String::from_utf8_lossy(&out.stdout)) else {
            let text = format!("{}{}", String::from_utf8_lossy(&out.stderr), String::from_utf8_lossy(&out.stdout));
            return Err(format!(
                "{}\n  If the credentials are missing, save them once with: xcrun notarytool store-credentials {profile}\n  (They cannot be read while the Mac's screen is locked.)",
                text.trim()
            ));
        };
        if status != "Accepted" {
            let log = run(Command::new("xcrun").args(["notarytool", "log", &id, "--keychain-profile", profile])).unwrap_or_else(|e| e);
            return Err(format!("Apple answered \"{status}\" for submission {id}\n{}", log.trim()));
        }
        run(Command::new("xcrun").args(["stapler", "staple"]).arg(app))?;
        // Ask Gatekeeper, as a player's Mac would.
        run(Command::new("spctl").args(["--assess", "--type", "execute"]).arg(app))?;
        Ok(())
    })();
    let _ = std::fs::remove_file(&upload);
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identities() {
        let text = r#"  1) 0123456789ABCDEF0123456789ABCDEF01234567 "Apple Development: A B (AAAAAAAAAA)"
  2) 89ABCDEF0123456789ABCDEF0123456789ABCDEF "Developer ID Application: A (b) C (BBBBBBBBBB)"
     2 valid identities found
"#;
        assert_eq!(
            parse_identities(text),
            vec![Identity {
                sha1: "89ABCDEF0123456789ABCDEF0123456789ABCDEF".into(),
                name: "Developer ID Application: A (b) C (BBBBBBBBBB)".into(),
            }]
        );
        assert!(parse_identities("     0 valid identities found\n").is_empty());
    }

    #[test]
    fn submissions() {
        let ok = r#"{"message":"Processing complete","id":"abc-1","status":"Accepted"}"#;
        assert_eq!(parse_submission(ok), Some(("abc-1".into(), "Accepted".into())));
        assert_eq!(timed_out(ok), None);
        let slow = r#"{"id":"abc-2","message":"Timeout of 1800 second(s) was reached before processing completed."}"#;
        assert_eq!(timed_out(slow), Some("abc-2".into()));
        assert_eq!(parse_submission("Error: No Keychain password item found"), None);
    }
}
