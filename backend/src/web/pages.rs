//! The pages and their templates. Each page is a struct deriving
//! [`Template`] with a [`Chrome`], which `base.html` renders: the top bar
//! with the signed-in user, the navigation, and the asset URLs.

use askama::Template;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Html;

use super::assets::Asset;
use super::backups::{SnapshotRow, Totals};
use super::session::{SignedIn, User};
use super::WebError;
use crate::auth::UserKeys;
use crate::backups::UserBackups;
use crate::routes::AppCtx;

/// What the base layout shows around every page.
pub struct Chrome {
    /// The signed-in user; `None` on pages for signed-out visitors, which
    /// then show neither navigation nor a sign-out button.
    pub user: Option<User>,
    /// The navigation entry of the page, marked as the current one.
    pub current: Option<Nav>,
}

/// An entry of the signed-in user's navigation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nav {
    Backups,
    Keys,
}

/// A navigation link as `base.html` renders it.
pub struct NavLink {
    pub href: &'static str,
    pub label: &'static str,
    pub current: bool,
}

impl Nav {
    const ALL: [Nav; 2] = [Nav::Backups, Nav::Keys];

    fn href_and_label(self) -> (&'static str, &'static str) {
        match self {
            Nav::Backups => ("/backups", "Backups"),
            Nav::Keys => ("/keys", "Keys"),
        }
    }
}

impl Chrome {
    pub fn signed_out() -> Self {
        Self {
            user: None,
            current: None,
        }
    }

    /// The chrome of the signed-in user's page that `current` links to.
    pub fn at(signed_in: SignedIn, current: Nav) -> Self {
        Self {
            user: Some(signed_in.user),
            current: Some(current),
        }
    }

    /// The navigation links, in order, with the current page's marked.
    pub fn nav(&self) -> Vec<NavLink> {
        Nav::ALL
            .into_iter()
            .map(|nav| {
                let (href, label) = nav.href_and_label();
                NavLink {
                    href,
                    label,
                    current: self.current == Some(nav),
                }
            })
            .collect()
    }

    pub fn style_url(&self) -> &'static str {
        Asset::Style.url()
    }

    pub fn htmx_url(&self) -> &'static str {
        Asset::Htmx.url()
    }

    pub fn copy_script_url(&self) -> &'static str {
        Asset::CopyScript.url()
    }

    pub fn icon_url(&self) -> &'static str {
        Asset::Icon.url()
    }
}

impl From<SignedIn> for Chrome {
    fn from(signed_in: SignedIn) -> Self {
        Self {
            user: Some(signed_in.user),
            current: None,
        }
    }
}

/// Render `page` as an HTML response.
pub fn render(page: &impl Template) -> Result<Html<String>, WebError> {
    Ok(Html(page.render()?))
}

/// The sign-in page, for signed-out visitors, with an optional notice
/// (such as "the sign-in was cancelled").
#[derive(Template)]
#[template(path = "sign_in.html")]
pub struct SignInPage {
    pub chrome: Chrome,
    pub notice: Option<&'static str>,
}

impl SignInPage {
    pub fn new(notice: Option<&'static str>) -> Self {
        Self {
            chrome: Chrome::signed_out(),
            notice,
        }
    }
}

/// The signed-in user's home page: where their backups and keys stand, with
/// links to both pages.
#[derive(Template)]
#[template(path = "home.html")]
pub struct HomePage {
    pub chrome: Chrome,
    /// All the user's snapshots.
    pub backups: Totals,
    /// The newest snapshot, if there is one.
    pub latest: Option<SnapshotRow>,
    /// The user's unrevoked API keys.
    pub active_keys: usize,
}

impl HomePage {
    async fn load(ctx: &AppCtx, signed_in: SignedIn) -> Result<Self, WebError> {
        let user_id = signed_in.user.github_id;
        let backups = UserBackups::of(user_id).list(&ctx.db).await?;
        let keys = UserKeys::of(user_id).list(&ctx.db).await?;
        Ok(Self {
            chrome: signed_in.into(),
            backups: backups.iter().collect(),
            // The list is newest first.
            latest: backups.into_iter().next().map(SnapshotRow::from),
            active_keys: keys.iter().filter(|key| !key.is_revoked()).count(),
        })
    }
}

/// The page for a GitHub account that is not on the allowlist.
#[derive(Template)]
#[template(path = "not_allowed.html")]
pub struct NotAllowedPage<'a> {
    pub chrome: Chrome,
    pub login: &'a str,
}

impl<'a> NotAllowedPage<'a> {
    pub fn new(login: &'a str) -> Self {
        Self {
            chrome: Chrome::signed_out(),
            login,
        }
    }
}

/// A failed request.
#[derive(Template)]
#[template(path = "error.html")]
pub struct ErrorPage {
    pub chrome: Chrome,
    pub title: &'static str,
    pub message: String,
}

impl ErrorPage {
    pub fn new(title: &'static str, message: String) -> Self {
        Self {
            chrome: Chrome::signed_out(),
            title,
            message,
        }
    }
}

/// A path that names no page.
#[derive(Template)]
#[template(path = "not_found.html")]
pub struct NotFoundPage {
    pub chrome: Chrome,
}

/// `GET /`: the home page when signed in, else the sign-in page.
pub async fn index(
    State(ctx): State<AppCtx>,
    signed_in: Option<SignedIn>,
) -> Result<Html<String>, WebError> {
    match signed_in {
        Some(signed_in) => render(&HomePage::load(&ctx, signed_in).await?),
        None => render(&SignInPage::new(None)),
    }
}

/// Any path outside the API that names no route: a 404 page in the site's
/// layout, with the top bar of a signed-in user when there is one.
pub async fn not_found(
    signed_in: Option<SignedIn>,
) -> Result<(StatusCode, Html<String>), WebError> {
    let chrome = signed_in.map_or_else(Chrome::signed_out, Chrome::from);
    Ok((StatusCode::NOT_FOUND, render(&NotFoundPage { chrome })?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOSTILE: &str = "<script>alert(1)</script>";

    /// Askama writes `<` and `>` as the numeric references `&#60;` and
    /// `&#62;` (not `&lt;`/`&gt;`).
    fn assert_escaped(html: &str) {
        assert!(html.contains("&#60;script&#62;alert(1)"), "{html}");
        assert!(!html.contains("<script>alert"));
    }

    fn home_page(user: User) -> HomePage {
        HomePage {
            chrome: Chrome {
                user: Some(user),
                current: None,
            },
            backups: Totals::default(),
            latest: None,
            active_keys: 0,
        }
    }

    #[test]
    fn a_display_name_is_html_escaped() {
        let page = home_page(User {
            github_id: 1,
            login: "octocat".into(),
            name: Some(HOSTILE.into()),
        });
        assert_escaped(&page.render().unwrap());
    }

    #[test]
    fn a_login_is_html_escaped_on_the_home_page() {
        let page = home_page(User {
            github_id: 1,
            login: HOSTILE.into(),
            name: None,
        });
        assert_escaped(&page.render().unwrap());
    }

    #[test]
    fn only_the_current_page_is_marked_in_the_navigation() {
        let user = User {
            github_id: 1,
            login: "octocat".into(),
            name: None,
        };
        let at_keys = Chrome::at(SignedIn { user: user.clone() }, Nav::Keys);
        assert!(at_keys.nav().iter().any(|link| link.current));
        let home = Chrome::from(SignedIn { user });
        assert!(home.nav().iter().all(|link| !link.current));
    }

    #[test]
    fn a_refused_login_is_html_escaped() {
        assert_escaped(&NotAllowedPage::new(HOSTILE).render().unwrap());
    }
}
