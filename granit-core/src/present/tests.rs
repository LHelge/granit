//! The presentation server over real loopback HTTP.

use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use super::*;
use crate::cave::Cave;

/// A cave with a few notes, its shared handle and a started server.
struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    server: PresentationServer,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("cave");
    let write = |rel: &str, content: &str| {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    };
    write("talk.md", "# One\n\n---\n\n# Two\n\n![](img/pic.png)\n");
    write("img/pic.png", "PNG");
    write("themed.md", "---\npresentation: corporate\n---\n# Themed\n");
    write("lost.md", "---\npresentation: gone\n---\n# Lost\n");
    write("Möte plan.md", "# Möte\n");
    write(".granit/config.yml", "secret: yes\n");
    write(".granit/presentations/corporate.css", "body { color: red }");
    write(".granit/presentations/logo.svg", "<svg/>");
    std::fs::write(dir.path().join("outside.txt"), "outside").unwrap();
    let cave = Cave::open(root.clone()).unwrap();
    let shared: SharedCave = Arc::new(Mutex::new(Some(cave)));
    let server = PresentationServer::start(shared, &tokio::runtime::Handle::current()).unwrap();
    Fixture {
        _dir: dir,
        root,
        server,
    }
}

/// A response's status, head and body.
struct Reply {
    status: u16,
    head: String,
    body: String,
}

impl Reply {
    fn header(&self, name: &str) -> Option<&str> {
        self.head.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case(name).then(|| value.trim())
        })
    }
}

/// GET `path` with the `Host` header `host` (none for `None`).
async fn get_with_host(addr: SocketAddr, path: &str, host: Option<&str>) -> Reply {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let host = host.map(|h| format!("Host: {h}\r\n")).unwrap_or_default();
    let request = format!("GET {path} HTTP/1.1\r\n{host}Connection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut bytes = Vec::new();
    tokio::time::timeout(Duration::from_secs(10), stream.read_to_end(&mut bytes))
        .await
        .expect("response in time")
        .unwrap();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let status = head
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    Reply {
        status,
        head: head.to_string(),
        body: body.to_string(),
    }
}

async fn get(server: &PresentationServer, path: &str) -> Reply {
    let host = format!("127.0.0.1:{}", server.addr().port());
    get_with_host(server.addr(), path, Some(&host)).await
}

/// The path part of a URL the server handed out.
fn path_of(url: &str) -> String {
    let rest = url.strip_prefix("http://").unwrap();
    rest[rest.find('/').unwrap()..].to_string()
}

/// `/<token>` of the server.
fn token_prefix(server: &PresentationServer) -> String {
    format!("/{}", server.shared.token)
}

#[tokio::test]
async fn present_returns_a_url_whose_page_holds_the_slides() {
    let f = fixture();
    let url = f.server.present("TALK").unwrap();
    let token = &f.server.shared.token;
    assert_eq!(token.len(), 32, "128 bits as hex");
    assert_eq!(
        url,
        format!(
            "http://127.0.0.1:{}/{token}/deck/talk",
            f.server.addr().port()
        )
    );
    assert!(f.server.is_presented("Talk"));

    let page = get(&f.server, &path_of(&url)).await;
    assert_eq!(page.status, 200, "{}", page.head);
    assert_eq!(page.header("cache-control"), Some("no-store"));
    assert!(page.body.contains("<h1>One</h1>"), "{}", page.body);
    assert_eq!(page.body.matches("<section class=\"slide").count(), 2);
    // Images and the template are relative http URLs of the server's routes.
    assert!(
        page.body
            .contains(&format!(r#"src="/{token}/cave/img/pic.png""#)),
        "{}",
        page.body
    );
    assert!(
        page.body.contains(&format!(
            r#"<link rel="stylesheet" href="/{token}/builtin/default.css">"#
        )),
        "{}",
        page.body
    );
    assert!(!page.body.contains("granit://"));

    let image = get(&f.server, &format!("/{token}/cave/img/pic.png")).await;
    assert_eq!(image.status, 200);
    assert_eq!(image.header("content-type"), Some("image/png"));
    assert_eq!(image.body, "PNG");
}

#[tokio::test]
async fn a_wrong_token_or_an_unknown_deck_is_not_found() {
    let f = fixture();
    let url = f.server.present("talk").unwrap();
    let path = path_of(&url);
    let wrong = path.replace(&f.server.shared.token, &"0".repeat(32));
    assert_eq!(get(&f.server, &wrong).await.status, 404);
    assert_eq!(get(&f.server, "/").await.status, 404);
    assert_eq!(
        get(
            &f.server,
            &format!("{}/deck/themed", token_prefix(&f.server))
        )
        .await
        .status,
        404,
        "a note not presented"
    );
    assert_eq!(get(&f.server, &path).await.status, 200);
}

#[tokio::test]
async fn a_foreign_host_is_refused() {
    let f = fixture();
    let path = path_of(&f.server.present("talk").unwrap());
    let port = f.server.addr().port();
    for host in [
        format!("evil.example:{port}"),
        format!("127.0.0.1:{}", port.wrapping_add(1)),
        "localhost".to_string(),
    ] {
        let reply = get_with_host(f.server.addr(), &path, Some(&host)).await;
        assert_eq!(reply.status, 403, "{host}");
    }
    let reply = get_with_host(f.server.addr(), &path, Some(&format!("localhost:{port}"))).await;
    assert_eq!(reply.status, 200);
}

#[tokio::test]
async fn no_path_escapes_its_root() {
    let f = fixture();
    let token = token_prefix(&f.server);
    for path in [
        "cave/../outside.txt",
        "cave/%2E%2E/outside.txt",
        "cave/img/%2E%2E/%2E%2E/outside.txt",
        "cave/%2Fetc%2Fpasswd",
        "cave/.granit/config.yml",
        "cave/%2Egranit/config.yml",
        "cave/img",
        "presentations/../config.yml",
        "presentations/%2E%2E/config.yml",
        "builtin/other.css",
    ] {
        let reply = get(&f.server, &format!("{token}/{path}")).await;
        assert_eq!(reply.status, 404, "{path}: {}", reply.body);
        assert!(!reply.body.contains("secret"), "{path}");
        assert!(!reply.body.contains("outside"), "{path}");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(
            f.root.parent().unwrap().join("outside.txt"),
            f.root.join("link.txt"),
        )
        .unwrap();
        let reply = get(&f.server, &format!("{token}/cave/link.txt")).await;
        assert_eq!(reply.status, 404);
    }
    // The template's assets are served through their own route.
    let logo = get(&f.server, &format!("{token}/presentations/logo.svg")).await;
    assert_eq!(logo.status, 200);
    assert_eq!(logo.header("content-type"), Some("image/svg+xml"));
    assert_eq!(logo.header("content-security-policy"), Some("sandbox"));
}

#[tokio::test]
async fn the_template_falls_back_to_the_built_in_one() {
    let f = fixture();
    let token = token_prefix(&f.server);
    let themed = get(&f.server, &path_of(&f.server.present("themed").unwrap())).await;
    assert!(
        themed.body.contains(&format!(
            r#"<link rel="stylesheet" href="{token}/presentations/corporate.css">"#
        )),
        "{}",
        themed.body
    );
    let lost = get(&f.server, &path_of(&f.server.present("lost").unwrap())).await;
    assert!(
        lost.body.contains(&format!(
            r#"<link rel="stylesheet" href="{token}/builtin/default.css">"#
        )),
        "a missing template: {}",
        lost.body
    );

    let css = get(&f.server, &format!("{token}/presentations/corporate.css")).await;
    assert_eq!(css.status, 200);
    assert_eq!(css.body, "body { color: red }");
    assert_eq!(css.header("cache-control"), Some("no-store"));
    assert_eq!(css.header("content-type"), Some("text/css; charset=utf-8"));

    let builtin = get(&f.server, &format!("{token}/builtin/default.css")).await;
    assert_eq!(builtin.status, 200);
    assert_eq!(builtin.body, fallback_template().1);
    assert_eq!(builtin.header("cache-control"), Some("no-store"));
}

#[tokio::test]
async fn a_slug_with_spaces_and_non_ascii_is_percent_encoded() {
    let f = fixture();
    let url = f.server.present("möte plan").unwrap();
    assert!(url.ends_with("/deck/M%C3%B6te%20plan"), "{url}");
    let page = get(&f.server, &path_of(&url)).await;
    assert_eq!(page.status, 200, "{}", page.body);
    assert!(
        page.body.contains("<title>Möte plan</title>"),
        "{}",
        page.body
    );
}

#[tokio::test]
async fn presenting_a_missing_note_fails() {
    let f = fixture();
    assert!(matches!(
        f.server.present("nothing"),
        Err(PresentError::Cave(CaveError::NotFound(_)))
    ));
}

#[tokio::test]
async fn update_changes_the_fragment_and_unchanged_renderings_send_nothing() {
    let f = fixture();
    let url = f.server.present("talk").unwrap();
    let slides = format!("{}/slides", path_of(&url));
    let before = get(&f.server, &slides).await;
    assert_eq!(before.status, 200);
    assert!(
        before.body.starts_with("<div id=\"granit-deck\""),
        "{}",
        before.body
    );

    // The body on disk again: nothing changed.
    let body = "# One\n\n---\n\n# Two\n\n![](img/pic.png)\n";
    assert!(!f.server.update("talk", body).unwrap());
    // A note not presented: nothing to update.
    assert!(!f.server.update("themed", "# x").unwrap());

    assert!(f
        .server
        .update("talk", "# One\n\n---\n\n# Two edited\n")
        .unwrap());
    let after = get(&f.server, &slides).await;
    assert!(after.body.contains("Two edited"), "{}", after.body);
    // The unchanged first slide keeps its hash.
    let first_hash = |body: &str| {
        let at = body.find("data-hash=\"").unwrap() + "data-hash=\"".len();
        body[at..at + 16].to_string()
    };
    assert_eq!(first_hash(&before.body), first_hash(&after.body));
    assert!(!f
        .server
        .update("talk", "# One\n\n---\n\n# Two edited\n")
        .unwrap());

    // A body is never read for frontmatter: the editor's text is all body.
    assert!(f.server.update("talk", "---\na: b\n---\n# Only\n").unwrap());
    let raw = get(&f.server, &slides).await;
    assert!(raw.body.contains("<h2>a: b</h2>"), "{}", raw.body);
}

/// Read from an event stream until `needle` has arrived `times` times.
async fn read_until(stream: &mut TcpStream, buffer: &mut String, needle: &str, times: usize) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while buffer.matches(needle).count() < times {
        let mut chunk = [0u8; 4096];
        let read = tokio::time::timeout_at(deadline, stream.read(&mut chunk))
            .await
            .unwrap_or_else(|_| panic!("no {needle:?} in time; got: {buffer}"))
            .unwrap();
        assert!(read > 0, "stream ended; got: {buffer}");
        buffer.push_str(&String::from_utf8_lossy(&chunk[..read]));
    }
}

async fn open_events(server: &PresentationServer, path: &str) -> TcpStream {
    let mut stream = TcpStream::connect(server.addr()).await.unwrap();
    let request = format!(
        "GET {path}/events HTTP/1.1\r\nHost: localhost:{}\r\nAccept: text/event-stream\r\n\r\n",
        server.addr().port()
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    stream
}

#[tokio::test]
async fn every_event_client_receives_a_change_after_update_and_the_close() {
    let f = fixture();
    let path = path_of(&f.server.present("talk").unwrap());
    let mut first = open_events(&f.server, &path).await;
    let mut second = open_events(&f.server, &path).await;
    let (mut a, mut b) = (String::new(), String::new());
    // On connecting, each gets the current revision.
    read_until(&mut first, &mut a, "event: change", 1).await;
    read_until(&mut second, &mut b, "event: change", 1).await;
    assert!(a.contains("text/event-stream"), "{a}");

    assert!(f.server.update("talk", "# Changed\n").unwrap());
    read_until(&mut first, &mut a, "event: change", 2).await;
    read_until(&mut second, &mut b, "event: change", 2).await;

    assert!(f.server.close("TALK"));
    assert!(!f.server.close("talk"));
    read_until(&mut first, &mut a, "event: closed", 1).await;
    read_until(&mut second, &mut b, "event: closed", 1).await;
    assert!(a.contains("data: closed"), "{a}");
    assert_eq!(get(&f.server, &path).await.status, 404);
    assert!(!f.server.is_presented("talk"));
}

#[tokio::test]
async fn follow_sends_the_carets_slide_and_never_a_change() {
    let f = fixture();
    let path = path_of(&f.server.present("talk").unwrap());
    let mut stream = open_events(&f.server, &path).await;
    let mut seen = String::new();
    read_until(&mut stream, &mut seen, "event: change", 1).await;
    assert!(
        !seen.contains("event: follow"),
        "nothing followed yet: {seen}"
    );

    // "# One\n\n---\n\n# Two\n…": the caret in the second slide.
    assert!(f.server.follow("TALK", 13));
    assert_eq!(f.server.followed("talk"), Some(1));
    read_until(&mut stream, &mut seen, "event: follow\ndata: 1\n", 1).await;
    // Another caret move in the same slide sends nothing; one back does.
    assert!(!f.server.follow("talk", 14));
    assert!(f.server.follow("talk", 0));
    read_until(&mut stream, &mut seen, "event: follow\ndata: 0\n", 1).await;
    assert_eq!(seen.matches("event: change").count(), 1, "{seen}");
    // A note not presented follows nothing.
    assert!(!f.server.follow("themed", 0));
    assert_eq!(f.server.followed("themed"), None);

    // A body with its caret: the change first, then the slide in it.
    let body = "# A\n\n---\n\n# B\n\n---\n\n# C\n";
    assert!(f.server.update("talk", body).unwrap());
    assert!(f.server.follow("talk", body.find("# C").unwrap()));
    read_until(&mut stream, &mut seen, "event: follow\ndata: 2\n", 1).await;
    let change = seen.rfind("event: change").unwrap();
    let follow = seen.rfind("event: follow").unwrap();
    assert!(change < follow, "{seen}");

    // A page connecting later gets the deck and the followed slide.
    let mut late = open_events(&f.server, &path).await;
    let mut later = String::new();
    read_until(&mut late, &mut later, "event: follow\ndata: 2\n", 1).await;
    assert!(later.contains("event: change"), "{later}");
}

#[tokio::test]
async fn an_edit_that_renders_the_same_still_moves_the_slides_offsets() {
    let f = fixture();
    let path = path_of(&f.server.present("talk").unwrap());
    let before = "# One\n\n---\n\n# Two\n";
    assert!(f.server.update("talk", before).unwrap());
    // The caret in `# One`; slide 0 ends at byte 11, after its `---` line.
    assert!(f.server.follow("talk", 5));
    assert_eq!(f.server.followed("talk"), Some(0));

    let mut stream = open_events(&f.server, &path).await;
    let mut seen = String::new();
    read_until(&mut stream, &mut seen, "event: follow\ndata: 0\n", 1).await;

    // Enter pressed four times after `# One`: the same HTML, new offsets.
    let after = "# One\n\n\n\n\n\n---\n\n# Two\n";
    assert!(
        !f.server.update("talk", after).unwrap(),
        "nothing to refetch"
    );
    // The caret at the start of the moved `---` line, past the old slide's
    // end (by the old offsets it would be in "Two"): still slide 0.
    let caret = "# One\n\n\n\n\n\n".len();
    assert!(caret >= "# One\n\n---\n".len());
    assert!(!f.server.follow("talk", caret));
    assert_eq!(f.server.followed("talk"), Some(0));
    // In the second slide by the new offsets.
    assert!(f.server.follow("talk", after.find("# Two").unwrap()));
    read_until(&mut stream, &mut seen, "event: follow\ndata: 1\n", 1).await;
    assert_eq!(seen.matches("event: change").count(), 1, "{seen}");
}

#[tokio::test]
async fn close_all_and_drop_end_every_deck() {
    let f = fixture();
    let talk = path_of(&f.server.present("talk").unwrap());
    let themed = path_of(&f.server.present("themed").unwrap());
    let mut a_stream = open_events(&f.server, &talk).await;
    let mut a = String::new();
    read_until(&mut a_stream, &mut a, "event: change", 1).await;
    f.server.close_all();
    read_until(&mut a_stream, &mut a, "event: closed", 1).await;
    assert_eq!(get(&f.server, &themed).await.status, 404);

    // Presenting again after a close starts a new deck.
    let talk_again = path_of(&f.server.present("talk").unwrap());
    let mut b_stream = open_events(&f.server, &talk_again).await;
    let mut b = String::new();
    read_until(&mut b_stream, &mut b, "event: change", 1).await;
    let Fixture { server, _dir, .. } = f;
    drop(server);
    read_until(&mut b_stream, &mut b, "event: closed", 1).await;
}

#[tokio::test]
async fn presented_slugs_lists_the_open_decks() {
    let f = fixture();
    assert!(f.server.presented_slugs().is_empty());
    f.server.present("TALK").unwrap();
    f.server.present("themed").unwrap();
    assert_eq!(f.server.presented_slugs(), ["talk", "themed"]);
    f.server.close("talk");
    assert_eq!(f.server.presented_slugs(), ["themed"]);
}
