//! The backups page: the signed-in user's snapshots, and deleting one.
//!
//! `GET /backups` lists every snapshot of the user, pending ones included,
//! grouped by cave: the caves in the order of their newest snapshot, and
//! within a cave the snapshots newest first, so that the snapshots of one
//! cave are read together. A quiet line above the table gives the number of
//! snapshots and their total size, and states the retention policy
//! (`RETENTION_KEEP`, from the server's configuration through `AppCtx`), so
//! that a snapshot the server pruned does not look lost; with a policy set,
//! each cave's heading counts its complete snapshots against the limit.
//! Restoring and downloading stay in the desktop app.
//!
//! Deleting takes a confirmation, as revoking a key does (see `super::keys`):
//! `GET /backups/{id}/delete` is the page that asks, for browsers without
//! htmx, and `POST /backups/{id}/delete` deletes through
//! [`UserBackups::delete`], the API's own code path, and redirects to
//! `/backups`. A snapshot that is already gone (deleted from Granit
//! meanwhile) is not an error: the list it lands on shows it gone.

use std::collections::HashMap;
use std::fmt;

use askama::Template;
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Redirect, Response};
use chrono::{DateTime, Utc};
use granit_api::BackupState;
use uuid::Uuid;

use super::pages::{render, Chrome, Nav};
use super::session::SignedIn;
use super::WebError;
use crate::backups::{Backup, UserBackups};
use crate::config::RetentionKeep;
use crate::error::ServerError;
use crate::routes::AppCtx;

/// A number of bytes, shown in the largest binary unit (KiB, MiB, …) that
/// keeps it at 1 or more, to one decimal.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct ByteSize(u64);

impl From<u64> for ByteSize {
    fn from(bytes: u64) -> Self {
        Self(bytes)
    }
}

impl fmt::Display for ByteSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const UNITS: [&str; 5] = ["KiB", "MiB", "GiB", "TiB", "PiB"];
        if self.0 < 1024 {
            return write!(f, "{} B", self.0);
        }
        let mut value = self.0 as f64 / 1024.0;
        let mut unit = UNITS[0];
        for next in &UNITS[1..] {
            // Rounded as it will be shown, so 1023.96 KiB reads "1.0 MiB".
            if (value * 10.0).round() / 10.0 < 1024.0 {
                break;
            }
            value /= 1024.0;
            unit = next;
        }
        write!(f, "{value:.1} {unit}")
    }
}

/// How many snapshots, and how many bytes they announced. Pending snapshots
/// count too: they take their place in the catalog until deleted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Totals {
    pub count: usize,
    pub size: ByteSize,
}

impl<'a> FromIterator<&'a Backup> for Totals {
    fn from_iter<I: IntoIterator<Item = &'a Backup>>(backups: I) -> Self {
        let (count, bytes) = backups
            .into_iter()
            .fold((0, 0u64), |(count, bytes), backup| {
                (count + 1, bytes.saturating_add(backup.info.size_bytes))
            });
        Self {
            count,
            size: bytes.into(),
        }
    }
}

impl fmt::Display for Totals {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let noun = if self.count == 1 {
            "snapshot"
        } else {
            "snapshots"
        };
        write!(f, "{} {noun}, {} in total", self.count, self.size)
    }
}

/// What the server keeps (`RETENTION_KEEP`), as the page states it in one
/// sentence, so that a pruned snapshot does not look like lost data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetentionPolicy(Option<RetentionKeep>);

impl From<Option<RetentionKeep>> for RetentionPolicy {
    fn from(keep: Option<RetentionKeep>) -> Self {
        Self(keep)
    }
}

impl fmt::Display for RetentionPolicy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            None => f.write_str("Backups are kept until you delete them."),
            Some(keep) if keep.get() == 1 => {
                f.write_str("Only the newest backup of each cave is kept.")
            }
            Some(keep) => write!(f, "The newest {keep} backups of each cave are kept."),
        }
    }
}

/// How many complete snapshots a cave has, out of the number the server
/// keeps. Pending snapshots do not count, as pruning leaves them alone. The
/// count may exceed the limit (it was lowered, and the cave has not been
/// backed up since; or the server's clock was set back, which leaves one
/// over): it is shown as it is, "15 of 12 kept".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeptCount {
    pub complete: usize,
    pub keep: RetentionKeep,
}

impl fmt::Display for KeptCount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} of {} kept", self.complete, self.keep)
    }
}

/// A snapshot as a row of the page shows it.
pub struct SnapshotRow {
    pub id: Uuid,
    pub cave_name: String,
    pub created_at: DateTime<Utc>,
    pub size: ByteSize,
    pub complete: bool,
    pub key_name: String,
}

impl From<Backup> for SnapshotRow {
    fn from(backup: Backup) -> Self {
        Self {
            id: backup.info.id,
            cave_name: backup.info.cave_name,
            created_at: backup.info.created_at,
            size: backup.info.size_bytes.into(),
            complete: backup.info.state == BackupState::Complete,
            key_name: backup.key_name,
        }
    }
}

/// The snapshots of one cave, newest first.
pub struct CaveSnapshots {
    pub name: String,
    pub totals: Totals,
    /// The cave's complete snapshots against the retention limit; `None`
    /// when the server keeps every snapshot.
    pub kept: Option<KeptCount>,
    pub snapshots: Vec<SnapshotRow>,
}

impl CaveSnapshots {
    /// Group `backups`, newest first, by cave name: the caves in the order
    /// of their newest snapshot, each keeping its snapshots newest first,
    /// and counted against `retention` when it is set.
    fn group(backups: Vec<Backup>, retention: Option<RetentionKeep>) -> Vec<CaveSnapshots> {
        let mut index: HashMap<String, usize> = HashMap::new();
        let mut caves: Vec<(String, Vec<Backup>)> = Vec::new();
        for backup in backups {
            match index.get(&backup.info.cave_name) {
                Some(&at) => caves[at].1.push(backup),
                None => {
                    index.insert(backup.info.cave_name.clone(), caves.len());
                    caves.push((backup.info.cave_name.clone(), vec![backup]));
                }
            }
        }
        caves
            .into_iter()
            .map(|(name, backups)| {
                let totals = backups.iter().collect();
                let snapshots: Vec<SnapshotRow> =
                    backups.into_iter().map(SnapshotRow::from).collect();
                CaveSnapshots {
                    name,
                    totals,
                    kept: retention.map(|keep| KeptCount {
                        complete: snapshots.iter().filter(|row| row.complete).count(),
                        keep,
                    }),
                    snapshots,
                }
            })
            .collect()
    }
}

/// The backups page.
#[derive(Template)]
#[template(path = "backups.html")]
pub struct BackupsPage {
    chrome: Chrome,
    totals: Totals,
    policy: RetentionPolicy,
    caves: Vec<CaveSnapshots>,
}

/// The page that asks before a snapshot is deleted, for browsers without
/// htmx.
#[derive(Template)]
#[template(path = "delete_backup.html")]
pub struct DeleteBackupPage {
    chrome: Chrome,
    snapshot: SnapshotRow,
}

/// `GET /backups`.
pub async fn page(State(ctx): State<AppCtx>, signed_in: SignedIn) -> Result<Response, WebError> {
    let backups = UserBackups::of(signed_in.user.github_id)
        .list(&ctx.db)
        .await?;
    let page = BackupsPage {
        chrome: Chrome::at(signed_in, Nav::Backups),
        totals: backups.iter().collect(),
        policy: ctx.retention.into(),
        caves: CaveSnapshots::group(backups, ctx.retention),
    };
    Ok(render(&page)?.into_response())
}

/// `GET /backups/{id}/delete`: ask whether to delete the snapshot. One that
/// is gone already leads back to the list.
pub async fn confirm_delete(
    State(ctx): State<AppCtx>,
    signed_in: SignedIn,
    Path(id): Path<String>,
) -> Result<Response, WebError> {
    let Some(backup) = UserBackups::of(signed_in.user.github_id)
        .get(&ctx.db, backup_id(&id)?)
        .await?
    else {
        return Ok(Redirect::to("/backups").into_response());
    };
    let page = DeleteBackupPage {
        chrome: Chrome::at(signed_in, Nav::Backups),
        snapshot: backup.into(),
    };
    Ok(render(&page)?.into_response())
}

/// `POST /backups/{id}/delete`: delete the snapshot, its record and its
/// archive, and go back to the backups page.
pub async fn delete(
    State(ctx): State<AppCtx>,
    signed_in: SignedIn,
    Path(id): Path<String>,
) -> Result<Response, WebError> {
    let id = backup_id(&id)?;
    match UserBackups::of(signed_in.user.github_id)
        .delete(&ctx.db, &ctx.storage, id)
        .await
    {
        Ok(()) => tracing::info!("{} deleted the backup {id}", signed_in.user.login),
        // Deleted meanwhile, from Granit or another tab: the list shows it
        // gone, which is what was asked for. Another user's snapshot is "not
        // found" in the same way and stays untouched.
        Err(ServerError::NotFound) => {}
        Err(error) => return Err(error.into()),
    }
    Ok(Redirect::to("/backups").into_response())
}

/// A backup id that is not one of the user's backups.
const NO_SUCH_BACKUP: WebError = WebError::NotFound("You have no such backup.");

/// The backup id in a path; one that does not parse names no backup.
fn backup_id(raw: &str) -> Result<Uuid, WebError> {
    raw.parse().map_err(|_| NO_SUCH_BACKUP)
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::header::LOCATION;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    use super::*;
    use crate::routes::router;
    use crate::routes::testing::{
        authed, create, insert_key, insert_key_for, page_request, sign_in, test_ctx, upload,
        with_retention, ARCHIVE, MONALISA_ID, MONALISA_LOGIN, OCTOCAT_ID, OCTOCAT_LOGIN,
    };

    async fn body_text(response: Response) -> String {
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    async fn send(ctx: &AppCtx, request: Request<Body>) -> Response {
        router(ctx.clone()).oneshot(request).await.unwrap()
    }

    async fn get_page(ctx: &AppCtx, uri: &str, cookie: &str) -> String {
        let response = send(ctx, page_request("GET", uri, cookie, Body::empty())).await;
        assert_eq!(response.status(), StatusCode::OK);
        body_text(response).await
    }

    fn as_htmx(mut request: Request<Body>) -> Request<Body> {
        request
            .headers_mut()
            .insert("hx-request", "true".parse().unwrap());
        request
    }

    /// A pending snapshot of `cave`, made with the key `token`.
    async fn pending(ctx: &AppCtx, token: &str, cave: &str) -> Uuid {
        create(ctx, token, cave).await.backup.id
    }

    /// A complete snapshot of `cave`, made with the key `token`.
    async fn complete(ctx: &AppCtx, token: &str, cave: &str) -> Uuid {
        let created = create(ctx, token, cave).await;
        assert_eq!(upload(ctx, &created, ARCHIVE).await, StatusCode::NO_CONTENT);
        let id = created.backup.id;
        let uri = format!("/api/v1/backups/{id}/complete");
        let response = send(ctx, authed("POST", &uri, token)).await;
        assert_eq!(response.status(), StatusCode::OK);
        id
    }

    async fn exists(ctx: &AppCtx, id: Uuid) -> bool {
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM backups WHERE id = $1")
            .bind(id)
            .fetch_one(&ctx.db)
            .await
            .unwrap();
        count == 1
    }

    fn delete_uri(id: Uuid) -> String {
        format!("/backups/{id}/delete")
    }

    #[test]
    fn a_size_is_shown_in_the_largest_unit_that_keeps_it_at_one_or_more() {
        let shown = |bytes: u64| ByteSize::from(bytes).to_string();
        assert_eq!(shown(0), "0 B");
        assert_eq!(shown(1023), "1023 B");
        assert_eq!(shown(1024), "1.0 KiB");
        assert_eq!(shown(1536), "1.5 KiB");
        assert_eq!(shown(5 * 1024 * 1024 + 300 * 1024), "5.3 MiB");
        assert_eq!(shown(1024 * 1024 - 1), "1.0 MiB");
        assert_eq!(shown(3 * 1024 * 1024 * 1024), "3.0 GiB");
    }

    #[test]
    fn totals_count_one_snapshot_in_the_singular() {
        let one = Totals {
            count: 1,
            size: 25.into(),
        };
        assert_eq!(one.to_string(), "1 snapshot, 25 B in total");
        let two = Totals {
            count: 2,
            size: 2048.into(),
        };
        assert_eq!(two.to_string(), "2 snapshots, 2.0 KiB in total");
    }

    #[test]
    fn the_policy_is_one_sentence_with_or_without_a_limit() {
        let policy = |keep: Option<u32>| {
            RetentionPolicy::from(keep.map(|n| n.to_string().parse().unwrap())).to_string()
        };
        assert_eq!(policy(None), "Backups are kept until you delete them.");
        assert_eq!(
            policy(Some(12)),
            "The newest 12 backups of each cave are kept."
        );
        assert_eq!(
            policy(Some(1)),
            "Only the newest backup of each cave is kept."
        );
    }

    #[tokio::test]
    async fn without_a_retention_limit_the_page_says_backups_are_kept_until_deleted() {
        let (_dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        complete(&ctx, &token, "notes").await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;

        let page = get_page(&ctx, "/backups", &cookie).await;
        assert!(page.contains(&format!(
            "1 snapshot, {} B in total. Backups are kept until you delete them.",
            ARCHIVE.len()
        )));
        assert!(!page.contains("each cave are kept"));
        assert!(!page.contains(" kept</span>"));
    }

    #[tokio::test]
    async fn with_a_retention_limit_each_cave_counts_its_complete_snapshots_against_it() {
        let (_dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        complete(&ctx, &token, "notes").await;
        complete(&ctx, &token, "notes").await;
        pending(&ctx, &token, "notes").await;
        pending(&ctx, &token, "drafts").await;
        let ctx = with_retention(&ctx, 12);
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;

        let page = get_page(&ctx, "/backups", &cookie).await;
        assert!(page.contains("in total. The newest 12 backups of each cave are kept."));
        assert!(!page.contains("kept until you delete them"));
        // The pending snapshot is listed but does not count against the limit.
        assert!(page.contains("notes <span class=\"muted\">· 3 snapshots,"));
        assert!(page.contains(">2 of 12 kept</span>"));
        assert!(page.contains(">0 of 12 kept</span>"));
        assert!(page.contains("out of the 12 the server keeps"));
    }

    #[tokio::test]
    async fn a_cave_over_a_lowered_limit_shows_its_real_count() {
        let (_dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        for _ in 0..3 {
            complete(&ctx, &token, "notes").await;
        }
        // The limit was lowered since; the cave has not been backed up again.
        let ctx = with_retention(&ctx, 2);
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;

        let page = get_page(&ctx, "/backups", &cookie).await;
        assert!(page.contains(">3 of 2 kept</span>"));
        assert!(page.contains("The newest 2 backups of each cave are kept."));
    }

    #[tokio::test]
    async fn a_user_without_backups_is_told_the_policy_too() {
        let (_dir, ctx) = test_ctx().await;
        let ctx = with_retention(&ctx, 12);
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;
        let page = get_page(&ctx, "/backups", &cookie).await;
        assert!(page.contains("You have no backups yet"));
        assert!(page.contains("The newest 12 backups of each cave are kept."));
    }

    #[tokio::test]
    async fn the_backups_page_needs_a_signed_in_user() {
        let (_dir, ctx) = test_ctx().await;
        let request = Request::builder()
            .uri("/backups")
            .body(Body::empty())
            .unwrap();
        let response = send(&ctx, request).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(response.headers()[LOCATION], "/");
    }

    #[tokio::test]
    async fn the_page_lists_only_the_users_own_backups_with_their_key_and_state() {
        let (_dir, ctx) = test_ctx().await;
        let (laptop, _) = insert_key(&ctx.db, "my-laptop").await;
        let (hers, _) = insert_key_for(&ctx.db, MONALISA_ID, MONALISA_LOGIN, "her-desktop").await;
        complete(&ctx, &laptop, "notes").await;
        pending(&ctx, &laptop, "notes").await;
        complete(&ctx, &hers, "her-cave").await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;

        let page = get_page(&ctx, "/backups", &cookie).await;
        assert!(page.contains("notes"));
        assert!(page.contains("my-laptop"));
        assert!(page.contains("Complete"));
        assert!(page.contains("Pending"));
        assert!(page.contains(&format!("{} B", ARCHIVE.len())));
        assert!(page.contains(&format!("2 snapshots, {} B in total", 2 * ARCHIVE.len())));
        assert!(page.contains("Date (UTC)"));
        assert!(page.contains("href=\"/backups\" aria-current=\"page\""));
        assert!(!page.contains("her-cave"));
        assert!(!page.contains("her-desktop"));
        // No download or restore in the browser.
        assert!(!page.contains("/download"));
        assert!(!page.contains("/archive"));
    }

    #[tokio::test]
    async fn snapshots_are_grouped_by_cave_newest_first() {
        let (_dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        let old_alpha = pending(&ctx, &token, "alpha").await;
        let beta = pending(&ctx, &token, "beta").await;
        let new_alpha = pending(&ctx, &token, "alpha").await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;

        let page = get_page(&ctx, "/backups", &cookie).await;
        let at = |id: Uuid| page.find(&delete_uri(id)).unwrap();
        // "alpha" holds the newest snapshot, so it comes first, with both
        // of its snapshots together; "beta" follows.
        assert!(at(new_alpha) < at(old_alpha));
        assert!(at(old_alpha) < at(beta));
        assert!(page.contains("alpha <span class=\"muted\">· 2 snapshots"));
        assert!(page.contains("beta <span class=\"muted\">· 1 snapshot,"));
    }

    #[tokio::test]
    async fn without_backups_the_page_says_how_to_make_the_first() {
        let (_dir, ctx) = test_ctx().await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;
        let page = get_page(&ctx, "/backups", &cookie).await;
        assert!(page.contains("You have no backups yet"));
        assert!(page.contains("<a href=\"/keys\">Keys</a>"));
        assert!(page.contains("Settings → Backup"));
        assert!(!page.contains("<table"));
    }

    #[tokio::test]
    async fn deleting_asks_first_without_htmx() {
        let (_dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        let id = complete(&ctx, &token, "notes").await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;

        let uri = delete_uri(id);
        let page = get_page(&ctx, &uri, &cookie).await;
        assert!(page.contains("notes"));
        assert!(page.contains("laptop"));
        assert!(page.contains(&format!("method=\"post\" action=\"{uri}\"")));
        assert!(exists(&ctx, id).await);
    }

    #[tokio::test]
    async fn deleting_a_snapshot_removes_its_record_and_archive() {
        let (dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        let id = complete(&ctx, &token, "notes").await;
        let kept = complete(&ctx, &token, "notes").await;
        let archive = dir.path().join(format!("archives/{id}.grnt"));
        assert!(archive.is_file());
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;

        let request = page_request("POST", &delete_uri(id), &cookie, Body::empty());
        let response = send(&ctx, request).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(response.headers()[LOCATION], "/backups");
        assert!(!exists(&ctx, id).await);
        assert!(!archive.exists());
        assert!(exists(&ctx, kept).await);

        // The API no longer lists it either.
        let response = send(&ctx, authed("GET", "/api/v1/backups", &token)).await;
        let listed: granit_api::ListBackupsResponse =
            crate::routes::testing::json_body(response).await;
        let ids: Vec<_> = listed.backups.iter().map(|b| b.id).collect();
        assert_eq!(ids, [kept]);
    }

    #[tokio::test]
    async fn a_pending_snapshot_can_be_deleted() {
        let (_dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        let id = pending(&ctx, &token, "notes").await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;

        let request = page_request("POST", &delete_uri(id), &cookie, Body::empty());
        let response = send(&ctx, request).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert!(!exists(&ctx, id).await);
    }

    #[tokio::test]
    async fn a_snapshot_deleted_meanwhile_just_leaves_the_list() {
        let (_dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        let id = complete(&ctx, &token, "notes").await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;
        // Granit deletes it first.
        let response = send(
            &ctx,
            authed("DELETE", &format!("/api/v1/backups/{id}"), &token),
        )
        .await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);

        let uri = delete_uri(id);
        for method in ["GET", "POST"] {
            let request = as_htmx(page_request(method, &uri, &cookie, Body::empty()));
            let response = send(&ctx, request).await;
            assert_eq!(response.status(), StatusCode::SEE_OTHER, "{method}");
            assert_eq!(response.headers()[LOCATION], "/backups");
            assert!(response.headers().get("hx-retarget").is_none());
        }
    }

    #[tokio::test]
    async fn another_users_snapshot_cannot_be_deleted_or_seen() {
        let (dir, ctx) = test_ctx().await;
        let (hers, _) = insert_key_for(&ctx.db, MONALISA_ID, MONALISA_LOGIN, "her-desktop").await;
        let id = complete(&ctx, &hers, "her-cave").await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;

        let uri = delete_uri(id);
        let response = send(&ctx, page_request("GET", &uri, &cookie, Body::empty())).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert!(!body_text(response).await.contains("her-cave"));
        let response = send(&ctx, page_request("POST", &uri, &cookie, Body::empty())).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);

        assert!(exists(&ctx, id).await);
        assert!(dir.path().join(format!("archives/{id}.grnt")).is_file());

        // She still sees and can delete it.
        let her_cookie = sign_in(&ctx, MONALISA_ID, MONALISA_LOGIN).await;
        assert!(get_page(&ctx, "/backups", &her_cookie)
            .await
            .contains("her-cave"));
        let response = send(&ctx, page_request("POST", &uri, &her_cookie, Body::empty())).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert!(!exists(&ctx, id).await);
    }

    #[tokio::test]
    async fn a_malformed_backup_id_is_not_found() {
        let (_dir, ctx) = test_ctx().await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;
        for method in ["GET", "POST"] {
            let request =
                page_request(method, "/backups/not-a-uuid/delete", &cookie, Body::empty());
            let response = send(&ctx, request).await;
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{method}");
            assert!(body_text(response).await.contains("no such backup"));
        }
    }

    #[tokio::test]
    async fn a_cross_site_delete_is_refused() {
        let (_dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        let id = complete(&ctx, &token, "notes").await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;
        let mut request = page_request("POST", &delete_uri(id), &cookie, Body::empty());
        request
            .headers_mut()
            .insert("origin", "https://evil.example".parse().unwrap());
        let response = send(&ctx, request).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert!(exists(&ctx, id).await);
    }

    #[tokio::test]
    async fn the_page_wires_deletion_for_htmx_and_for_plain_forms() {
        let (_dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        let id = complete(&ctx, &token, "notes").await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;
        let page = get_page(&ctx, "/backups", &cookie).await;
        let uri = delete_uri(id);
        assert!(page.contains("id=\"backups\""));
        assert!(page.contains(&format!("method=\"get\" action=\"{uri}\"")));
        assert!(page.contains(&format!("hx-post=\"{uri}\"")));
        assert!(page.contains("hx-confirm=\"Delete the snapshot of “notes” from "));
        assert!(page.contains("hx-target=\"#backups\" hx-select=\"#backups\""));
        // Nothing the Content-Security-Policy would block.
        assert!(!page.contains("hx-on"));
        assert!(!page.contains("style=\""));
        assert!(!page.contains(" onclick"));
    }

    #[tokio::test]
    async fn a_hostile_cave_name_is_html_escaped() {
        let (_dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        let id = pending(&ctx, &token, "<script>alert(1)</script>").await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;
        for uri in ["/backups".to_string(), delete_uri(id), "/".to_string()] {
            let page = get_page(&ctx, &uri, &cookie).await;
            assert!(page.contains("&#60;script&#62;alert(1)"), "{uri}");
            assert!(!page.contains("<script>alert"), "{uri}");
        }
    }

    #[tokio::test]
    async fn the_home_page_sums_up_backups_and_keys() {
        let (_dir, ctx) = test_ctx().await;
        let (token, _) = insert_key(&ctx.db, "laptop").await;
        let (_, revoked) = insert_key(&ctx.db, "old").await;
        crate::auth::UserKeys::of(OCTOCAT_ID)
            .revoke(&ctx.db, revoked)
            .await
            .unwrap();
        complete(&ctx, &token, "notes").await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;

        let page = get_page(&ctx, "/", &cookie).await;
        assert!(page.contains("<a href=\"/backups\">Backups</a>"));
        assert!(page.contains("<a href=\"/keys\">Keys</a>"));
        assert!(page.contains(&format!("1 snapshot, {} B in total", ARCHIVE.len())));
        assert!(page.contains("Latest: “notes”"));
        assert!(page.contains("1 active key."));
    }

    #[tokio::test]
    async fn the_home_page_of_a_new_user_points_to_the_first_steps() {
        let (_dir, ctx) = test_ctx().await;
        let cookie = sign_in(&ctx, OCTOCAT_ID, OCTOCAT_LOGIN).await;
        let page = get_page(&ctx, "/", &cookie).await;
        assert!(page.contains("No snapshots yet."));
        assert!(page.contains("No active keys."));
    }
}
