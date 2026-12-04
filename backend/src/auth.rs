//! API keys: issuing, listing and revoking a user's keys, and authenticating
//! API requests by them.
//!
//! A key belongs to a user and is created on the web UI's keys page. Its
//! token is random and shown to the user once; the database keeps only its
//! SHA-256. A handler that takes an [`AuthedKey`] runs only for a request
//! whose `Authorization: Bearer` token hashes to an unrevoked key, and acts
//! for the key's user: any unrevoked key of a user reaches all of that
//! user's backups. Revoking a key refuses its next request and touches
//! nothing else.
//!
//! `GITHUB_ALLOWED_USERS` is the one gate for the API too: a key whose
//! owner's login is not on the list is refused on every request, as the web
//! session is, and works again once the login is back on it. Nothing is
//! deleted either way.
//!
//! A key's `last_used_at` is refreshed by authenticated requests, but only
//! when the recorded time is older than [`LAST_USED_RESOLUTION`], so a busy
//! client does not write to the catalog on every request. A failed refresh
//! is logged and the request goes on.

use std::str::FromStr;

use axum::extract::FromRequestParts;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use base64::Engine;
use chrono::{DateTime, Utc};
use rand::RngCore;
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use uuid::Uuid;

use crate::error::ServerError;
use crate::routes::AppCtx;
use crate::secret::Secret;

/// Prefix on every issued API key, so keys are recognizable in configs.
const KEY_PREFIX: &str = "grnt_";

/// How stale a key's `last_used_at` may get before a request refreshes it.
pub const LAST_USED_RESOLUTION: chrono::Duration = chrono::Duration::minutes(5);

/// The longest key name, in characters.
pub const MAX_KEY_NAME_CHARS: usize = 64;

/// The authenticated API key, extracted from the `Authorization` header: an
/// unrevoked key whose owner is on the allowlist.
pub struct AuthedKey {
    pub api_key_id: Uuid,
    /// The key's owner, the GitHub id of a user; the request acts for them.
    pub user_id: i64,
}

impl FromRequestParts<AppCtx> for AuthedKey {
    type Rejection = ServerError;

    async fn from_request_parts(parts: &mut Parts, ctx: &AppCtx) -> Result<Self, Self::Rejection> {
        let token = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .ok_or(ServerError::Unauthorized)?;

        let hash = hash_token(token);
        let key_hash = hash.as_slice();
        let key = sqlx::query!(
            r#"SELECT k.id AS "id!: Uuid", k.user_id AS "user_id!: i64", u.login AS "login!",
                      k.last_used_at AS "last_used_at: DateTime<Utc>"
               FROM api_keys k JOIN users u ON u.github_id = k.user_id
               WHERE k.key_hash = $1 AND k.revoked_at IS NULL"#,
            key_hash,
        )
        .fetch_optional(&ctx.db)
        .await?
        .ok_or(ServerError::Unauthorized)?;

        if !ctx.web.allowed_users.allows(&key.login) {
            tracing::info!(
                "refused an API key of {}, who is not in GITHUB_ALLOWED_USERS",
                key.login
            );
            return Err(ServerError::Unauthorized);
        }

        let now = Utc::now();
        if key
            .last_used_at
            .is_none_or(|at| now - at >= LAST_USED_RESOLUTION)
        {
            // Bookkeeping only: a failed write (a catalog locked past the
            // busy timeout, say) must not fail the request it describes.
            let recorded = sqlx::query!(
                "UPDATE api_keys SET last_used_at = $2 WHERE id = $1",
                key.id,
                now,
            )
            .execute(&ctx.db)
            .await;
            if let Err(err) = recorded {
                tracing::warn!("cannot record the last use of API key {}: {err}", key.id);
            }
        }
        Ok(AuthedKey {
            api_key_id: key.id,
            user_id: key.user_id,
        })
    }
}

/// Generate a fresh API key. Returns the token to hand to the user (shown
/// exactly once) and the hash to persist. The token is 256 bits of CSPRNG
/// output, which is why plain SHA-256 (rather than a password KDF) is enough
/// for storage: brute force is infeasible and the deterministic hash allows an
/// indexed lookup per request.
fn generate_api_key() -> (Secret, [u8; 32]) {
    let mut secret = [0u8; 32];
    rand::rng().fill_bytes(&mut secret);
    let token = format!(
        "{KEY_PREFIX}{}",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(secret)
    );
    let hash = hash_token(&token);
    (Secret::new(token), hash)
}

/// The value stored in `api_keys.key_hash` for `token`: its SHA-256.
pub fn hash_token(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

/// The name a user gives a key, such as the computer it is for: trimmed,
/// not empty and at most [`MAX_KEY_NAME_CHARS`] characters. Names need not
/// be unique.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyName(String);

/// Why a key name was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KeyNameError {
    #[error("Give the key a name, such as the computer it is for.")]
    Empty,
    #[error("A key name can be at most {MAX_KEY_NAME_CHARS} characters long.")]
    TooLong,
}

impl FromStr for KeyName {
    type Err = KeyNameError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let name = value.trim();
        if name.is_empty() {
            Err(KeyNameError::Empty)
        } else if name.chars().count() > MAX_KEY_NAME_CHARS {
            Err(KeyNameError::TooLong)
        } else {
            Ok(Self(name.to_string()))
        }
    }
}

impl AsRef<str> for KeyName {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

/// An API key as its owner sees it on the keys page.
#[derive(Debug, Clone)]
pub struct ApiKey {
    pub id: Uuid,
    pub name: String,
    pub created_at: DateTime<Utc>,
    /// The last authenticated request, to within [`LAST_USED_RESOLUTION`].
    pub last_used_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
}

impl ApiKey {
    pub fn is_revoked(&self) -> bool {
        self.revoked_at.is_some()
    }
}

/// The API keys of one user. Every query is scoped to the user, so another
/// user's key is "not found".
#[derive(Debug, Clone, Copy)]
pub struct UserKeys {
    user_id: i64,
}

impl UserKeys {
    /// The keys of the user with GitHub id `user_id`.
    pub fn of(user_id: i64) -> Self {
        Self { user_id }
    }

    /// All the user's keys, revoked ones included, newest first.
    pub async fn list(self, db: &SqlitePool) -> Result<Vec<ApiKey>, sqlx::Error> {
        sqlx::query_as!(
            ApiKey,
            r#"SELECT id AS "id: Uuid", name,
                      created_at AS "created_at: DateTime<Utc>",
                      last_used_at AS "last_used_at: DateTime<Utc>",
                      revoked_at AS "revoked_at: DateTime<Utc>"
               FROM api_keys WHERE user_id = $1
               ORDER BY created_at DESC, id"#,
            self.user_id,
        )
        .fetch_all(db)
        .await
    }

    /// The user's key `id`, if they have one by that id.
    pub async fn get(self, db: &SqlitePool, id: Uuid) -> Result<Option<ApiKey>, sqlx::Error> {
        sqlx::query_as!(
            ApiKey,
            r#"SELECT id AS "id: Uuid", name,
                      created_at AS "created_at: DateTime<Utc>",
                      last_used_at AS "last_used_at: DateTime<Utc>",
                      revoked_at AS "revoked_at: DateTime<Utc>"
               FROM api_keys WHERE id = $1 AND user_id = $2"#,
            id,
            self.user_id,
        )
        .fetch_optional(db)
        .await
    }

    /// Create a key named `name` and return it with its token, which is
    /// not stored and so cannot be shown again.
    pub async fn create(
        self,
        db: &SqlitePool,
        name: &KeyName,
    ) -> Result<(ApiKey, Secret), sqlx::Error> {
        let (token, hash) = generate_api_key();
        let key = ApiKey {
            id: Uuid::new_v4(),
            name: name.as_ref().to_string(),
            created_at: Utc::now(),
            last_used_at: None,
            revoked_at: None,
        };
        let key_hash = hash.as_slice();
        sqlx::query!(
            "INSERT INTO api_keys (id, user_id, name, key_hash, created_at)
             VALUES ($1, $2, $3, $4, $5)",
            key.id,
            self.user_id,
            key.name,
            key_hash,
            key.created_at,
        )
        .execute(db)
        .await?;
        Ok((key, token))
    }

    /// Revoke the user's key `id`: its next request is refused, and the
    /// backups it made stay. Revoking a revoked key keeps its first
    /// revocation time. Returns whether the user has a key by that id.
    pub async fn revoke(self, db: &SqlitePool, id: Uuid) -> Result<bool, sqlx::Error> {
        let now = Utc::now();
        // SQLite counts a matched row as changed even when the value stays.
        let revoked = sqlx::query!(
            "UPDATE api_keys SET revoked_at = coalesce(revoked_at, $3)
             WHERE id = $1 AND user_id = $2",
            id,
            self.user_id,
            now,
        )
        .execute(db)
        .await?;
        Ok(revoked.rows_affected() == 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::routes::testing::{
        add_user, MONALISA_ID, MONALISA_LOGIN, OCTOCAT_ID, OCTOCAT_LOGIN,
    };

    fn name(value: &str) -> KeyName {
        value.parse().unwrap()
    }

    #[test]
    fn generated_keys_are_unique_and_hash_consistently() {
        let (token_a, hash_a) = generate_api_key();
        let (token_b, hash_b) = generate_api_key();
        assert_ne!(token_a.expose(), token_b.expose());
        assert_ne!(hash_a, hash_b);
        assert!(token_a.expose().starts_with(KEY_PREFIX));
        assert_eq!(hash_token(token_a.expose()), hash_a);
    }

    #[test]
    fn a_key_name_is_trimmed() {
        assert_eq!(name("  laptop \n").as_ref(), "laptop");
    }

    #[test]
    fn an_empty_or_blank_key_name_is_refused() {
        for value in ["", "   ", "\t\n"] {
            assert_eq!(value.parse::<KeyName>(), Err(KeyNameError::Empty));
        }
    }

    #[test]
    fn a_key_name_longer_than_the_limit_is_refused() {
        let longest = "é".repeat(MAX_KEY_NAME_CHARS);
        assert!(longest.parse::<KeyName>().is_ok());
        let longer = format!("{longest}x");
        assert_eq!(longer.parse::<KeyName>(), Err(KeyNameError::TooLong));
    }

    #[tokio::test]
    async fn a_created_key_stores_only_the_hash_of_its_token() {
        let (_dir, pool) = crate::db::open_temp().await;
        add_user(&pool, OCTOCAT_ID, OCTOCAT_LOGIN).await;
        let (key, token) = UserKeys::of(OCTOCAT_ID)
            .create(&pool, &name("laptop"))
            .await
            .unwrap();
        let stored: Vec<u8> = sqlx::query_scalar("SELECT key_hash FROM api_keys WHERE id = $1")
            .bind(key.id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(stored, hash_token(token.expose()));
        let listed = UserKeys::of(OCTOCAT_ID).list(&pool).await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "laptop");
        assert!(!listed[0].is_revoked());
        assert!(listed[0].last_used_at.is_none());
    }

    #[tokio::test]
    async fn duplicate_key_names_are_allowed() {
        let (_dir, pool) = crate::db::open_temp().await;
        add_user(&pool, OCTOCAT_ID, OCTOCAT_LOGIN).await;
        let keys = UserKeys::of(OCTOCAT_ID);
        keys.create(&pool, &name("laptop")).await.unwrap();
        keys.create(&pool, &name("laptop")).await.unwrap();
        assert_eq!(keys.list(&pool).await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_user_sees_and_revokes_only_their_own_keys() {
        let (_dir, pool) = crate::db::open_temp().await;
        add_user(&pool, OCTOCAT_ID, OCTOCAT_LOGIN).await;
        add_user(&pool, MONALISA_ID, MONALISA_LOGIN).await;
        let (theirs, _) = UserKeys::of(MONALISA_ID)
            .create(&pool, &name("desktop"))
            .await
            .unwrap();
        let mine = UserKeys::of(OCTOCAT_ID);
        assert!(mine.list(&pool).await.unwrap().is_empty());
        assert!(mine.get(&pool, theirs.id).await.unwrap().is_none());
        assert!(!mine.revoke(&pool, theirs.id).await.unwrap());
        let still = UserKeys::of(MONALISA_ID)
            .get(&pool, theirs.id)
            .await
            .unwrap()
            .unwrap();
        assert!(!still.is_revoked());
    }

    #[tokio::test]
    async fn revoking_twice_keeps_the_first_time() {
        let (_dir, pool) = crate::db::open_temp().await;
        add_user(&pool, OCTOCAT_ID, OCTOCAT_LOGIN).await;
        let keys = UserKeys::of(OCTOCAT_ID);
        let (key, _) = keys.create(&pool, &name("laptop")).await.unwrap();
        assert!(keys.revoke(&pool, key.id).await.unwrap());
        let first = keys.get(&pool, key.id).await.unwrap().unwrap().revoked_at;
        assert!(first.is_some());
        assert!(keys.revoke(&pool, key.id).await.unwrap());
        let second = keys.get(&pool, key.id).await.unwrap().unwrap().revoked_at;
        assert_eq!(first, second);
    }

    #[tokio::test]
    async fn an_unknown_key_is_not_revoked() {
        let (_dir, pool) = crate::db::open_temp().await;
        assert!(!UserKeys::of(OCTOCAT_ID)
            .revoke(&pool, Uuid::new_v4())
            .await
            .unwrap());
    }
}
