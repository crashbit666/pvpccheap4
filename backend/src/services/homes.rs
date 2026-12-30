//! Homes: each has its devices, rules, phones, zone and tariff. Its owner can
//! share it with other users, who use the devices and rules but do not manage
//! the home (provider accounts, zone and tariff, members).
//!
//! The app says which home a request is about in the `X-Home-Id` header.
//! Versions from before homes do not send it: they see the user's first own one.

use crate::{
    db::DbPool,
    schema::{home_invites, home_members, homes, phones},
    services::auth::Claims,
};
use actix_web::{
    FromRequest, HttpRequest, HttpResponse,
    dev::Payload,
    error::{ErrorInternalServerError, ErrorNotFound, ErrorUnauthorized},
    web,
};
use chrono::{Duration, NaiveDateTime};
use diesel::prelude::*;
use rand::RngExt;
use sha2::{Digest, Sha256};
use std::{future::Future, pin::Pin};

pub const HEADER: &str = "X-Home-Id";
/// How long an invitation can be used
const INVITE_HOURS: i64 = 48;
const CODE_CHARS: usize = 8;
/// Without the ones that look alike (0/O, 1/I/L, U/V)
const CODE_ALPHABET: &[u8] = b"23456789ABCDEFGHJKMNPQRSTWXYZ";
pub const MAX_MEMBERS: i64 = 10;

/// The logged-in user and the home of the request, which they can use
#[derive(Debug, Clone, Copy)]
pub struct HomeAccess {
    pub user_id: i32,
    pub home_id: i32,
    pub owner_id: i32,
}

impl HomeAccess {
    pub fn is_owner(&self) -> bool {
        self.user_id == self.owner_id
    }

    /// The answer to a member who tries what only the owner can do
    pub fn owner_only(&self) -> Result<(), HttpResponse> {
        if self.is_owner() {
            Ok(())
        } else {
            Err(HttpResponse::Forbidden().body("Only the owner of the home can do this"))
        }
    }
}

/// The first home the user created
pub fn default_home(conn: &mut PgConnection, user_id: i32) -> QueryResult<i32> {
    homes::table
        .filter(homes::owner_id.eq(user_id))
        .order(homes::id.asc())
        .select(homes::id)
        .first(conn)
}

/// The home, when the user owns it or it is shared with them
pub fn access(
    conn: &mut PgConnection,
    user_id: i32,
    home_id: i32,
) -> QueryResult<Option<HomeAccess>> {
    let shared = home_members::table
        .filter(home_members::user_id.eq(user_id))
        .select(home_members::home_id);
    let owner: Option<i32> = homes::table
        .find(home_id)
        .filter(homes::owner_id.eq(user_id).or(homes::id.eq_any(shared)))
        .select(homes::owner_id)
        .first(conn)
        .optional()?;
    Ok(owner.map(|owner_id| HomeAccess {
        user_id,
        home_id,
        owner_id,
    }))
}

impl FromRequest for HomeAccess {
    type Error = actix_web::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Self, Self::Error>>>>;

    fn from_request(req: &HttpRequest, payload: &mut Payload) -> Self::Future {
        let claims = Claims::from_request(req, payload);
        let asked = req
            .headers()
            .get(HEADER)
            .map(|value| value.to_str().ok().and_then(|v| v.parse::<i32>().ok()));
        let pool = req.app_data::<web::Data<DbPool>>().cloned();
        Box::pin(async move {
            let user_id: i32 = claims
                .await?
                .sub
                .parse()
                .map_err(|_| ErrorUnauthorized("Invalid Token"))?;
            let pool = pool.ok_or_else(|| ErrorInternalServerError("No database"))?;
            let found = web::block(move || -> Result<Option<HomeAccess>, String> {
                let mut conn = pool.get().map_err(|e| e.to_string())?;
                let home_id = match asked {
                    // A header that is not a number is no home at all
                    Some(None) => return Ok(None),
                    Some(Some(id)) => id,
                    None => default_home(&mut conn, user_id).map_err(|e| e.to_string())?,
                };
                access(&mut conn, user_id, home_id).map_err(|e| e.to_string())
            })
            .await
            .map_err(|_| ErrorInternalServerError("Error loading the home"))?
            .map_err(|_| ErrorInternalServerError("Error loading the home"))?;
            found.ok_or_else(|| ErrorNotFound("Home not found"))
        })
    }
}

/// What people type: without spaces or dashes, in capitals
fn normalize(code: &str) -> String {
    code.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

fn hash(code: &str) -> String {
    hex::encode(Sha256::digest(normalize(code).as_bytes()))
}

/// A new code to join the home; the ones not used yet stop working
pub fn create_invite(
    conn: &mut PgConnection,
    home_id: i32,
) -> QueryResult<(String, NaiveDateTime)> {
    let code: String = {
        let mut rng = rand::rng();
        (0..CODE_CHARS)
            .map(|_| CODE_ALPHABET[rng.random_range(0..CODE_ALPHABET.len())] as char)
            .collect()
    };
    let now = crate::time::now_naive();
    let expires_at = now + Duration::hours(INVITE_HOURS);
    conn.transaction(|conn| {
        diesel::delete(
            home_invites::table
                .filter(home_invites::home_id.eq(home_id))
                .filter(home_invites::used_at.is_null()),
        )
        .execute(conn)?;
        diesel::insert_into(home_invites::table)
            .values((
                home_invites::home_id.eq(home_id),
                home_invites::code_hash.eq(hash(&code)),
                home_invites::created_at.eq(now),
                home_invites::expires_at.eq(expires_at),
            ))
            .execute(conn)
    })?;
    Ok((code, expires_at))
}

#[derive(Debug, PartialEq)]
pub enum JoinError {
    /// Wrong, used or expired
    BadCode,
    /// Their own home, or one they are already in
    AlreadyIn,
    Full,
    Database,
}

impl From<diesel::result::Error> for JoinError {
    fn from(e: diesel::result::Error) -> Self {
        log::error!("Could not join a home: {}", e);
        JoinError::Database
    }
}

/// Uses the code: the user is now in its home. A code that does not end up
/// adding anybody can still be used.
pub fn join(conn: &mut PgConnection, user_id: i32, code: &str) -> Result<i32, JoinError> {
    conn.transaction(|conn| {
        let now = crate::time::now_naive();
        let home_id: i32 = diesel::update(
            home_invites::table
                .filter(home_invites::code_hash.eq(hash(code)))
                .filter(home_invites::used_at.is_null())
                .filter(home_invites::expires_at.gt(now)),
        )
        .set(home_invites::used_at.eq(now))
        .returning(home_invites::home_id)
        .get_result(conn)
        .optional()?
        .ok_or(JoinError::BadCode)?;
        if access(conn, user_id, home_id)?.is_some() {
            return Err(JoinError::AlreadyIn);
        }
        let members: i64 = home_members::table
            .filter(home_members::home_id.eq(home_id))
            .count()
            .get_result(conn)?;
        if members >= MAX_MEMBERS {
            return Err(JoinError::Full);
        }
        diesel::insert_into(home_members::table)
            .values((
                home_members::home_id.eq(home_id),
                home_members::user_id.eq(user_id),
                home_members::joined_at.eq(now),
            ))
            .execute(conn)?;
        Ok(home_id)
    })
}

/// Takes somebody out of the home, with their phones. False when they were not in it.
pub fn remove_member(conn: &mut PgConnection, home_id: i32, user_id: i32) -> QueryResult<bool> {
    conn.transaction(|conn| {
        let removed = diesel::delete(home_members::table.find((home_id, user_id))).execute(conn)?;
        if removed > 0 {
            diesel::delete(
                phones::table
                    .filter(phones::home_id.eq(home_id))
                    .filter(phones::user_id.eq(user_id)),
            )
            .execute(conn)?;
        }
        Ok(removed > 0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_code_as_people_type_it() {
        assert_eq!(hash("ABCD2345"), hash(" abcd-2345 "));
        assert_ne!(hash("ABCD2345"), hash("ABCD2346"));
    }

    #[test]
    fn test_owner_only() {
        let home = |user_id| HomeAccess {
            user_id,
            home_id: 7,
            owner_id: 1,
        };
        assert!(home(1).owner_only().is_ok());
        assert_eq!(home(2).owner_only().unwrap_err().status(), 403);
    }
}
