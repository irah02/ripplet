//! What a release says about itself, who signed it, and fetching it.

use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The most `update.json` can be.
pub(crate) const LARGEST_NEWS: u64 = 1 << 20;
/// The most a release file can be.
pub(crate) const LARGEST_FILE: u64 = 1 << 30;

/// The file as published: `signed` is the text of a [`Release`].
#[derive(Deserialize, Serialize)]
struct Signed {
    signed: String,
    /// Ed25519 over `signed`'s bytes, in hexadecimal.
    signature: String,
}

/// A release, as its `update.json` describes it.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct Release {
    pub(crate) version: String,
    /// What's new, as in CHANGELOG.md.
    pub(crate) notes: String,
    pub(crate) files: Vec<ReleaseFile>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct ReleaseFile {
    /// `linux-x86_64`, `windows-x86_64` or `macos-aarch64`.
    pub(crate) system: String,
    pub(crate) name: String,
    pub(crate) size: u64,
    /// In hexadecimal.
    pub(crate) sha256: String,
}

impl Release {
    pub(crate) fn file(&self) -> Option<&ReleaseFile> {
        let system = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
        self.files.iter().find(|f| f.system == system)
    }
}

fn parse(version: &str) -> Option<[u64; 3]> {
    let mut parts = version.trim().split('.').map(|p| p.parse().ok());
    let v = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(v)
}

/// Whether `a` is a later version than `b`. Never for something else than
/// three numbers.
pub(crate) fn newer(a: &str, b: &str) -> bool {
    matches!((parse(a), parse(b)), (Some(a), Some(b)) if a > b)
}

fn from_hex(text: &str) -> Option<Vec<u8>> {
    (text.len().is_multiple_of(2) && text.bytes().all(|b| b.is_ascii_hexdigit())).then(|| {
        (0..text.len()).step_by(2).filter_map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok()).collect()
    })
}

/// Reads an `update.json`, which must be signed with `key`.
pub(crate) fn read_release(bytes: &[u8], key: &[u8; 32]) -> Result<Release, String> {
    let bad = |_| "The update information can't be read".to_string();
    let signed: Signed = serde_json::from_slice(bytes).map_err(|e| bad(e.to_string()))?;
    let key = ed25519_dalek::VerifyingKey::from_bytes(key).map_err(|e| e.to_string())?;
    let signature = from_hex(&signed.signature)
        .and_then(|s| ed25519_dalek::Signature::from_slice(&s).ok())
        .ok_or("The update's signature can't be read")?;
    key.verify_strict(signed.signed.as_bytes(), &signature)
        .map_err(|_| "The update isn't signed by the app's makers, so it was ignored")?;
    let release: Release = serde_json::from_str(&signed.signed).map_err(|e| bad(e.to_string()))?;
    // They become part of an address and a file name.
    let plain = |n: &str| n.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
    if parse(&release.version).is_none() || !release.files.iter().all(|f| plain(&f.name)) {
        return Err(bad(String::new()));
    }
    Ok(release)
}

fn agent(name: &str, body: Duration) -> ureq::Agent {
    // Deprecated for lacking post-quantum key exchange; the other provider
    // needs a C toolchain with assembler on every system we build on, and
    // what is fetched is public and signed.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    ureq::Agent::config_builder()
        .https_only(true)
        .user_agent(name)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_recv_body(Some(body))
        .tls_config(ureq::tls::TlsConfig::builder().unversioned_rustls_crypto_provider(provider).build())
        .build()
        .new_agent()
}

/// What [`get`] says when the server has no such file.
pub(crate) const NOT_THERE: &str = "The download server doesn't have this file";

/// Asks for a file that may be large. An hour is plenty for a slow line, but
/// not forever.
pub(crate) fn get(address: &str, name: &str) -> Result<ureq::Body, String> {
    get_within(address, name, Duration::from_secs(60 * 60))
}

/// Asks for a file that has to be there within `body`.
pub(crate) fn get_within(address: &str, name: &str, body: Duration) -> Result<ureq::Body, String> {
    match agent(name, body).get(address).call() {
        Ok(response) => Ok(response.into_body()),
        Err(ureq::Error::StatusCode(404)) => Err(NOT_THERE.to_string()),
        Err(ureq::Error::StatusCode(code)) => Err(format!("The download server answered with error {code}")),
        Err(e) => Err(format!("Couldn't reach the download server: {e}")),
    }
}

/// Copies `from` to `to`, which must turn out to be exactly `file`.
pub(crate) fn receive(
    from: impl Read,
    to: &Path,
    file: &ReleaseFile,
    progress: impl FnMut(f32) -> bool,
) -> Result<(), String> {
    if file.size > LARGEST_FILE {
        return Err("The update is too large".to_string());
    }
    copy(from, to, file.size, &file.sha256, progress)
}

/// Copies `from` to `to`, which must turn out to have this size and checksum.
pub(crate) fn copy(
    mut from: impl Read,
    to: &Path,
    size: u64,
    sha256: &str,
    mut progress: impl FnMut(f32) -> bool,
) -> Result<(), String> {
    use std::io::Write;
    let mut out = std::fs::File::create(to).map_err(|e| format!("Couldn't write {}: {e}", to.display()))?;
    let (mut hash, mut have, mut buffer) = (Sha256::new(), 0u64, vec![0u8; 1 << 16]);
    loop {
        let n = from.read(&mut buffer).map_err(|e| format!("The download stopped: {e}"))?;
        if n == 0 {
            break;
        }
        have += n as u64;
        if have > size {
            break;
        }
        hash.update(&buffer[..n]);
        out.write_all(&buffer[..n]).map_err(|e| format!("Couldn't write {}: {e}", to.display()))?;
        if !progress(have as f32 / size.max(1) as f32) {
            return Err("Cancelled".to_string());
        }
    }
    out.sync_all().map_err(|e| format!("Couldn't write {}: {e}", to.display()))?;
    let right = from_hex(sha256).is_some_and(|want| want == hash.finalize().as_slice());
    if have != size || !right {
        return Err("The download is damaged. Nothing was changed; please try again".to_string());
    }
    Ok(())
}

/// The part of `changelog` about `version`, without its heading.
pub(crate) fn section<'a>(changelog: &'a str, version: &str) -> Option<&'a str> {
    let mut found = None;
    let mut at = 0;
    for line in changelog.split_inclusive('\n') {
        if let Some(heading) = line.strip_prefix("## ") {
            if let Some(from) = found {
                return Some(changelog[from..at].trim());
            }
            if heading.split_whitespace().next() == Some(version) {
                found = Some(at + line.len());
            }
        }
        at += line.len();
    }
    found.map(|from| changelog[from..].trim())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::install::{remove, tests::folder};
    use ed25519_dalek::{Signer, SigningKey};
    use serde_json::{Value, json};

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn release(name: &str) -> String {
        json!({ "version": "9.0.0", "notes": "- New", "files": [
            { "system": "linux-x86_64", "name": name, "size": 3, "sha256": hex(&Sha256::digest(b"new")) }
        ]})
        .to_string()
    }

    fn sign(key: &SigningKey, text: &str) -> Vec<u8> {
        let signature = hex(&key.sign(text.as_bytes()).to_bytes());
        json!({ "signed": text, "signature": signature }).to_string().into_bytes()
    }

    #[test]
    fn only_later_versions_are_newer() {
        assert!(newer("0.10.0", "0.9.9") && newer("1.0.0", "0.99.99"));
        assert!(!newer("0.3.0", "0.3.0") && !newer("0.2.9", "0.3.0"));
        assert!(!newer("1.0.0-beta", "0.3.0") && !newer("1.0", "0.3.0") && !newer("0.4.0", ""));
    }

    #[test]
    fn an_update_must_be_signed_with_our_key() {
        let key = SigningKey::from_bytes(&[7; 32]);
        let ours = key.verifying_key().to_bytes();
        let good = sign(&key, &release("Quire.AppImage"));
        assert_eq!(read_release(&good, &ours).unwrap().version, "9.0.0");
        // Another key, a changed text, no signature.
        assert!(read_release(&sign(&SigningKey::from_bytes(&[8; 32]), &release("a")), &ours).is_err());
        let changed = String::from_utf8(good).unwrap().replace("9.0.0", "9.0.1");
        assert!(read_release(changed.as_bytes(), &ours).unwrap_err().contains("signed"));
        assert!(read_release(release("a").as_bytes(), &ours).is_err());
        // Names can't lead elsewhere, even signed.
        assert!(read_release(&sign(&key, &release("../../x")), &ours).is_err());
    }

    #[test]
    fn a_wrong_download_is_refused() {
        let dir = folder("receive");
        let to = dir.join("file");
        let file: ReleaseFile =
            serde_json::from_value(serde_json::from_str::<Value>(&release("a")).unwrap()["files"][0].clone())
                .unwrap();
        assert_eq!(receive(&b"new"[..], &to, &file, |_| true), Ok(()));
        assert_eq!(std::fs::read(&to).unwrap(), b"new");
        for wrong in [&b"neW"[..], b"ne", b"new and more", b""] {
            assert!(receive(wrong, &to, &file, |_| true).unwrap_err().contains("damaged"));
        }
        assert_eq!(receive(&b"new"[..], &to, &file, |_| false).unwrap_err(), "Cancelled");
        remove(&dir);
    }

    #[test]
    fn a_changelog_has_a_section_for_each_version() {
        let log = "# Changes\n\n## 2.0.0 (today)\n\n- Two\n\n## 1.0.0\n\n- One\n";
        assert_eq!(section(log, "2.0.0"), Some("- Two"));
        assert_eq!(section(log, "1.0.0"), Some("- One"));
        assert_eq!(section(log, "1.0"), None);
    }

    /// What `release.py` makes is what this accepts: its key, its signature
    /// and its notes. Linux only: elsewhere `openssl` may lack Ed25519.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_release_script_signs_what_is_accepted() {
        use std::process::Command;
        let dir = folder("script");
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("release.py");
        let key = dir.join("key.pem");
        std::fs::write(dir.join("CHANGELOG.md"), "# Log\n\n## 1.2.3\n\n- “New”\n\n## 1.2.2\n\n- Old\n")
            .unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[package]\nversion = \"1.2.3\"\n").unwrap();
        std::fs::write(dir.join("App.AppImage"), "new").unwrap();
        let run = |args: &[&str]| {
            let mut command = Command::new("python3");
            command.arg("-I").arg(&script).args(args).current_dir(&dir);
            if let Ok(key) = std::fs::read_to_string(&key) {
                command.env("UPDATE_KEY", key);
            }
            let done = command.output().expect("python3 is installed");
            let text =
                String::from_utf8_lossy(if done.status.success() { &done.stdout } else { &done.stderr });
            (done.status.success(), text.into_owned())
        };
        let (made, public) = run(&["keygen", "key.pem"]);
        assert!(made, "{public}");
        let public = public.lines().last().unwrap().trim().to_string();
        assert!(!run(&["keygen", "key.pem"]).0, "a key is never overwritten");
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&key).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert!(run(&["check", "1.2.3"]).0 && !run(&["check", "1.2.4"]).0);
        let (signed, error) = run(&["sign", "1.2.3", ".", "linux-x86_64=App.AppImage"]);
        assert!(signed, "{error}");
        let release =
            read_release(&std::fs::read(dir.join("update.json")).unwrap(), &crate::key(&public)).unwrap();
        assert_eq!((release.version.as_str(), release.notes.as_str()), ("1.2.3", "- “New”"));
        assert_eq!(receive(&b"new"[..], &dir.join("got"), &release.files[0], |_| true), Ok(()));
        remove(&dir);
    }
}
