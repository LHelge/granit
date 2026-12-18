//! The updater against a local HTTP server and a key pair made in the test.
//! Nothing here reaches the release endpoint or touches an installed app.

use std::collections::HashMap;
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use super::*;

/// An HTTP server on 127.0.0.1 answering GETs of fixed paths, recording the
/// paths asked for.
struct Server {
    url: String,
    routes: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    requests: Arc<Mutex<Vec<String>>>,
}

impl Server {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let routes: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::default();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let (served, seen) = (routes.clone(), requests.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut request = Vec::new();
                let mut buf = [0u8; 1024];
                while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => request.extend_from_slice(&buf[..n]),
                    }
                }
                let request = String::from_utf8_lossy(&request);
                let path = request
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or_default()
                    .to_string();
                seen.lock().unwrap().push(path.clone());
                let body = served.lock().unwrap().get(&path).cloned();
                let (status, body) = match body {
                    Some(body) => ("200 OK", body),
                    None => ("404 Not Found", Vec::new()),
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        Self {
            url,
            routes,
            requests,
        }
    }

    /// Serve `body` at `path`.
    fn route(&self, path: &str, body: Vec<u8>) {
        self.routes.lock().unwrap().insert(path.to_string(), body);
    }

    fn requested(&self, path: &str) -> bool {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .any(|seen| seen == path)
    }
}

/// A release key pair: the public key as `granit.key.pub` holds it, and a
/// signer producing the `.sig` files' content.
struct Keys(minisign::KeyPair);

impl Keys {
    // Ed25519, as the release key in `granit.key.pub` is (cargo-packager
    // signs with it), rather than minisign's new SLH-DSA default.
    fn new() -> Self {
        Self(
            minisign::KeyPair::generate_unencrypted_keypair(minisign::KeyAlgorithm::Ed25519)
                .unwrap(),
        )
    }

    fn public_key(&self) -> String {
        let text = self.0.pk.to_box().unwrap().into_string();
        base64::engine::general_purpose::STANDARD.encode(text)
    }

    fn sign(&self, data: &[u8]) -> String {
        let signature = minisign::sign(Some(&self.0.pk), &self.0.sk, data, None, None).unwrap();
        base64::engine::general_purpose::STANDARD.encode(signature.into_string())
    }
}

const TARGET: &str = "linux-x86_64";

fn manifest(version: &str, target: &str, url: &str, signature: &str) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "version": version,
        "notes": "- Faster search",
        "pub_date": "2026-11-28T10:00:00Z",
        "platforms": {
            target: { "signature": signature, "url": url },
        },
    }))
    .unwrap()
}

/// A fake AppImage: ELF magic, then the AppImage type-2 magic at offset 8.
fn app_image(content: &str) -> Vec<u8> {
    let mut bytes = b"\x7fELF\x02\x01\x01\x00AI\x02\x00\x00\x00\x00\x00".to_vec();
    bytes.extend_from_slice(content.as_bytes());
    bytes
}

/// An installed AppImage with mode 0755 in a fresh directory.
fn installed_app_image(dir: &tempfile::TempDir) -> PathBuf {
    let path = dir.path().join("Granit.AppImage");
    std::fs::write(&path, app_image("old")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    path
}

fn updater(server: &Server, keys: &Keys, current: &str, install: Install) -> Updater {
    Updater::new(UpdaterConfig {
        manifest_url: format!("{}/latest.json", server.url),
        public_key: keys.public_key(),
        current_version: current.to_string(),
        target: TARGET.to_string(),
        install,
    })
    .unwrap()
}

/// A server publishing `version` of `artifact` for [`TARGET`] with
/// `signature` (the artifact's own, unless a test forges it).
fn release_server(version: &str, artifact: &[u8], signature: &str) -> Server {
    let server = Server::start();
    let url = format!("{}/artifact", server.url);
    server.route("/artifact", artifact.to_vec());
    server.route("/latest.json", manifest(version, TARGET, &url, signature));
    server
}

#[tokio::test]
async fn a_newer_version_installs_and_keeps_the_permissions() {
    let keys = Keys::new();
    let new = app_image("new");
    let server = release_server("1.3.0", &new, &keys.sign(&new));
    let dir = tempfile::tempdir().unwrap();
    let path = installed_app_image(&dir);

    let updater = updater(&server, &keys, "1.2.0", Install::AppImage(path.clone()));
    let outcome = updater.update().await.unwrap();

    assert_eq!(
        outcome,
        UpdateOutcome::Installed(InstalledUpdate {
            version: "1.3.0".into(),
            notes: Some("- Faster search".into()),
            run_on_quit: None,
        })
    );
    assert_eq!(std::fs::read(&path).unwrap(), new);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o755, "the AppImage stays executable");
    }
    let leftovers: Vec<_> = std::fs::read_dir(dir.path()).unwrap().collect();
    assert_eq!(leftovers.len(), 1, "no staging file is left behind");

    // Checked again before a restart, the installed version is the baseline.
    assert_eq!(updater.update().await.unwrap(), UpdateOutcome::UpToDate);
}

#[tokio::test]
async fn the_same_or_an_older_version_does_not_install() {
    let keys = Keys::new();
    let new = app_image("new");
    for (current, published) in [("1.3.0", "1.3.0"), ("1.3.0", "v1.2.9"), ("2.0.0", "1.9.9")] {
        let server = release_server(published, &new, &keys.sign(&new));
        let dir = tempfile::tempdir().unwrap();
        let path = installed_app_image(&dir);

        let updater = updater(&server, &keys, current, Install::AppImage(path.clone()));
        assert_eq!(updater.update().await.unwrap(), UpdateOutcome::UpToDate);
        assert_eq!(std::fs::read(&path).unwrap(), app_image("old"));
        assert!(
            !server.requested("/artifact"),
            "nothing is downloaded for {published} over {current}"
        );
    }
}

#[tokio::test]
async fn a_wrong_signature_is_refused_and_nothing_is_replaced() {
    let keys = Keys::new();
    let new = app_image("new");
    let forged = [
        // Signed by another key.
        Keys::new().sign(&new),
        // Signed by the release key, but over other bytes.
        keys.sign(&app_image("other")),
        // Not a signature at all.
        "bm90IGEgc2lnbmF0dXJl".to_string(),
    ];
    for signature in forged {
        let server = release_server("1.3.0", &new, &signature);
        let dir = tempfile::tempdir().unwrap();
        let path = installed_app_image(&dir);

        let updater = updater(&server, &keys, "1.2.0", Install::AppImage(path.clone()));
        let err = updater.update().await.unwrap_err();
        assert!(matches!(err, UpdateError::Signature(_)), "{err}");
        assert_eq!(std::fs::read(&path).unwrap(), app_image("old"));
        assert!(server.requested("/artifact"));
    }
}

#[tokio::test]
async fn a_signature_that_is_not_base64_is_refused_and_nothing_is_replaced() {
    let keys = Keys::new();
    let new = app_image("new");
    let server = release_server("1.3.0", &new, "%% not base64 %%");
    let dir = tempfile::tempdir().unwrap();
    let path = installed_app_image(&dir);

    let updater = updater(&server, &keys, "1.2.0", Install::AppImage(path.clone()));
    let err = updater.update().await.unwrap_err();
    assert!(matches!(err, UpdateError::SignatureEncoding(_)), "{err}");
    assert_eq!(std::fs::read(&path).unwrap(), app_image("old"));
}

#[tokio::test]
async fn an_unknown_platform_key_means_no_update() {
    let keys = Keys::new();
    let new = app_image("new");
    let server = Server::start();
    let url = format!("{}/artifact", server.url);
    server.route("/artifact", new.clone());
    server.route(
        "/latest.json",
        manifest("9.0.0", "plan9-mips", &url, &keys.sign(&new)),
    );
    let dir = tempfile::tempdir().unwrap();
    let path = installed_app_image(&dir);

    let updater = updater(&server, &keys, "1.2.0", Install::AppImage(path.clone()));
    assert_eq!(updater.update().await.unwrap(), UpdateOutcome::UpToDate);
    assert_eq!(std::fs::read(&path).unwrap(), app_image("old"));
    assert!(!server.requested("/artifact"));
}

#[tokio::test]
async fn a_missing_manifest_is_an_error_that_changes_nothing() {
    let server = Server::start();
    let dir = tempfile::tempdir().unwrap();
    let path = installed_app_image(&dir);
    let updater = updater(
        &server,
        &Keys::new(),
        "1.2.0",
        Install::AppImage(path.clone()),
    );

    let err = updater.update().await.unwrap_err();
    assert!(matches!(err, UpdateError::Status(_)), "{err}");
    assert_eq!(std::fs::read(&path).unwrap(), app_image("old"));
    // The running flag is cleared after a failure.
    assert!(matches!(
        updater.update().await.unwrap_err(),
        UpdateError::Status(_)
    ));
}

#[tokio::test]
async fn a_bundle_update_replaces_the_app_bundle() {
    let keys = Keys::new();
    let archive = bundle_archive("Granit.app", "new");
    let server = release_server("1.3.0", &archive, &keys.sign(&archive));
    let dir = tempfile::tempdir().unwrap();
    let bundle = installed_bundle(&dir);

    let updater = updater(&server, &keys, "1.2.0", Install::Bundle(bundle.clone()));
    assert!(matches!(
        updater.update().await.unwrap(),
        UpdateOutcome::Installed(_)
    ));
    assert_bundle(&bundle, "new");
}

#[tokio::test]
async fn an_installer_update_is_staged_for_the_quit() {
    let keys = Keys::new();
    let installer = b"MZ fake installer".to_vec();
    let server = release_server("1.3.0", &installer, &keys.sign(&installer));
    let dir = tempfile::tempdir().unwrap();
    let staging_dir = dir.path().join("staging");
    std::fs::create_dir_all(&staging_dir).unwrap();
    std::fs::write(staging_dir.join("Granit_1.2.5_setup.exe"), "an older one").unwrap();

    let updater = updater(
        &server,
        &keys,
        "1.2.0",
        Install::Installer {
            staging_dir: staging_dir.clone(),
        },
    );
    let UpdateOutcome::Installed(installed) = updater.update().await.unwrap() else {
        panic!("the update installs");
    };
    let staged = staging_dir.join("Granit_1.3.0_setup.exe");
    assert_eq!(installed.run_on_quit, Some(staged.clone()));
    assert_eq!(std::fs::read(&staged).unwrap(), installer);
    assert!(!staging_dir.join("Granit_1.2.5_setup.exe").exists());
}

#[test]
fn a_manifest_with_extra_fields_parses() {
    let json = br#"{
        "version": "v1.4.0",
        "notes": "Notes",
        "pub_date": "2026-11-28T10:00:00.000Z",
        "something_new": { "nested": [1, 2] },
        "platforms": {
            "linux-x86_64": { "signature": "c2ln", "url": "https://x/a.AppImage", "size": 5 },
            "linux-x86_64-appimage": { "signature": "c2ln", "url": "https://x/b" },
            "future-os-arch": { "signature": "c2ln", "url": "https://x/c", "format": "new" }
        }
    }"#;
    let manifest: Manifest = serde_json::from_slice(json).unwrap();
    assert_eq!(manifest.version, "v1.4.0");
    let release = manifest
        .release_for(&Version::new(1, 3, 9), "linux-x86_64")
        .unwrap()
        .unwrap();
    assert_eq!(release.version, Version::new(1, 4, 0));
    assert_eq!(release.url, "https://x/a.AppImage");
    assert_eq!(release.notes.as_deref(), Some("Notes"));

    // A manifest without notes or platforms parses too, and offers nothing.
    let bare: Manifest = serde_json::from_slice(br#"{"version": "2.0.0"}"#).unwrap();
    assert_eq!(
        bare.release_for(&Version::new(1, 0, 0), TARGET).unwrap(),
        None
    );
    let invalid: Manifest = serde_json::from_slice(br#"{"version": "not a version"}"#).unwrap();
    assert!(invalid.release_for(&Version::new(1, 0, 0), TARGET).is_err());
}

#[test]
fn prereleases_compare_as_semver() {
    let manifest = |version: &str| Manifest {
        version: version.into(),
        notes: None,
        platforms: HashMap::from([(
            TARGET.to_string(),
            PlatformAsset {
                signature: String::new(),
                url: String::new(),
            },
        )]),
    };
    let current = Version::parse("1.3.0-rc.1").unwrap();
    assert!(manifest("1.3.0")
        .release_for(&current, TARGET)
        .unwrap()
        .is_some());
    assert!(manifest("1.3.0-beta.1")
        .release_for(&current, TARGET)
        .unwrap()
        .is_none());
}

#[test]
fn the_release_key_is_the_published_one() {
    // The key must decode, and must stay the one existing installs trust.
    let decoded = decode_base64_text(PUBLIC_KEY).unwrap();
    PublicKey::decode(&decoded).unwrap();
    let published =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../granit.key.pub"))
            .unwrap();
    assert_eq!(published.trim(), PUBLIC_KEY);
}

#[test]
fn the_bundle_is_found_from_its_executable() {
    assert_eq!(
        bundle_of(Path::new("/Applications/Granit.app/Contents/MacOS/granit")),
        Some(PathBuf::from("/Applications/Granit.app"))
    );
    assert_eq!(bundle_of(Path::new("/usr/bin/granit")), None);
    assert_eq!(
        bundle_of(Path::new("/work/target/release/Contents/MacOS/granit")),
        None
    );
}

#[test]
fn pending_notes_show_once_for_the_running_version() {
    let pending = |version: &str| PendingUpdate {
        version: version.into(),
        notes: None,
    };
    assert_eq!(
        pending_notes(Some(pending("1.3.0")), "1.3.0"),
        PendingNotes::Show(pending("1.3.0"))
    );
    assert_eq!(
        pending_notes(Some(pending("v1.3.0")), "1.3.0"),
        PendingNotes::Show(pending("v1.3.0"))
    );
    assert_eq!(
        pending_notes(Some(pending("1.3.0")), "1.4.0"),
        PendingNotes::ClearStale
    );
    assert_eq!(pending_notes(None, "1.3.0"), PendingNotes::None);
    assert_eq!(pending("1.3.0").notes_markdown(), NO_RELEASE_NOTES);
}

// The swaps on their own.

/// An installed bundle whose executable holds `content`.
fn installed_bundle(dir: &tempfile::TempDir) -> PathBuf {
    let bundle = dir.path().join("Granit.app");
    std::fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
    std::fs::write(bundle.join("Contents/MacOS/granit"), "old").unwrap();
    std::fs::write(bundle.join("Contents/Info.plist"), "old plist").unwrap();
    bundle
}

fn assert_bundle(bundle: &Path, content: &str) {
    assert_eq!(
        std::fs::read_to_string(bundle.join("Contents/MacOS/granit")).unwrap(),
        content
    );
    let siblings: Vec<_> = std::fs::read_dir(bundle.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(
        siblings,
        ["Granit.app"],
        "nothing is left beside the bundle"
    );
}

/// A `.app.tar.gz` as cargo-packager makes it: `<top>/Contents/…`.
fn bundle_archive(top: &str, content: &str) -> Vec<u8> {
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::default(),
    ));
    let mut add = |path: &str, data: &[u8], mode: u32| {
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(mode);
        header.set_cksum();
        builder.append_data(&mut header, path, data).unwrap();
    };
    add(
        &format!("{top}/Contents/MacOS/granit"),
        content.as_bytes(),
        0o755,
    );
    add(&format!("{top}/Contents/Info.plist"), b"new plist", 0o644);
    builder.into_inner().unwrap().finish().unwrap()
}

#[test]
fn the_bundle_swap_keeps_the_executable_bit() {
    let dir = tempfile::tempdir().unwrap();
    let bundle = installed_bundle(&dir);
    replace_bundle(&bundle, &bundle_archive("Granit.app", "new")).unwrap();
    assert_bundle(&bundle, "new");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(bundle.join("Contents/MacOS/granit"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111, "the executable stays executable");
    }
}

#[test]
fn a_failed_bundle_swap_leaves_the_old_app() {
    let dir = tempfile::tempdir().unwrap();
    let bundle = installed_bundle(&dir);
    let not_a_bundle = {
        let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
            Vec::new(),
            flate2::Compression::default(),
        ));
        let mut header = tar::Header::new_gnu();
        header.set_size(3);
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, "Granit.app/README", &b"new"[..])
            .unwrap();
        builder.into_inner().unwrap().finish().unwrap()
    };
    let mut escaping = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::default(),
    ));
    let mut header = tar::Header::new_gnu();
    header.set_size(3);
    header.set_mode(0o644);
    // `append_data` refuses `..`, so the name is written into the header.
    header.as_gnu_mut().unwrap().name[..23].copy_from_slice(b"Granit.app/../../escape");
    header.set_cksum();
    escaping.append(&header, &b"bad"[..]).unwrap();
    let escaping = escaping.into_inner().unwrap().finish().unwrap();

    for archive in [
        b"not gzip at all".to_vec(),
        bundle_archive("Other", "new"),
        not_a_bundle,
        escaping,
        {
            let mut two = bundle_archive("Granit.app", "new");
            two.truncate(two.len() / 2);
            two
        },
    ] {
        assert!(replace_bundle(&bundle, &archive).is_err());
        // Also: nothing escaped beside the bundle.
        assert_bundle(&bundle, "old");
    }
}

#[test]
fn a_failed_app_image_swap_leaves_the_old_app() {
    let dir = tempfile::tempdir().unwrap();
    let path = installed_app_image(&dir);
    let err = replace_app_image(&path, b"#!/bin/sh\necho not an AppImage").unwrap_err();
    assert!(matches!(err, UpdateError::Package(_)), "{err}");
    assert_eq!(std::fs::read(&path).unwrap(), app_image("old"));

    // A file that is gone is not created.
    let missing = dir.path().join("missing.AppImage");
    assert!(replace_app_image(&missing, &app_image("new")).is_err());
    assert!(!missing.exists());
}

#[test]
fn the_app_image_swap_follows_a_symlink_to_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = installed_app_image(&dir);
    #[cfg(unix)]
    {
        let link = dir.path().join("granit");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        replace_app_image(&link, &app_image("new")).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), app_image("new"));
        assert!(std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
    }
}

#[test]
fn an_installer_that_is_not_one_is_not_staged() {
    let dir = tempfile::tempdir().unwrap();
    let staging = dir.path().join("staging");
    assert!(stage_installer(&staging, "setup.exe", b"\x7fELF").is_err());
    assert!(!staging.exists());
}
