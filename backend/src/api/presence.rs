//! The phones registered to tell whether somebody is at home. They only say
//! home or away, never where they are.

use crate::{db::DbPool, schema::phones, services::auth::Claims};
use actix_web::{HttpResponse, Responder, delete, get, post, put, web};
use chrono::{Duration, NaiveDateTime};
use diesel::prelude::*;
use serde::{Deserialize, Serialize};

const MAX_PHONES: i64 = 10;
const MAX_NAME_CHARS: usize = 60;
/// The app reports every hour or so, crossing or not
const SILENT_HOURS: i64 = 24;

#[derive(Serialize)]
pub struct PhoneResponse {
    pub installation_id: String,
    pub name: String,
    pub at_home: bool,
    /// Last time it reported, in the user's local time
    pub seen_at: NaiveDateTime,
    /// It has not reported for a day: what it last said may no longer be true
    pub silent: bool,
}

#[derive(Serialize)]
pub struct PresenceResponse {
    pub phones: Vec<PhoneResponse>,
    /// Phones are registered and all of them are away
    pub nobody_home: bool,
}

#[derive(Deserialize)]
pub struct RegisterPhoneRequest {
    pub name: String,
    pub at_home: bool,
}

#[derive(Deserialize)]
pub struct PhoneStateRequest {
    pub at_home: bool,
}

fn is_silent(seen_at: NaiveDateTime, now: NaiveDateTime) -> bool {
    now - seen_at >= Duration::hours(SILENT_HOURS)
}

/// The random id the app makes for itself (a UUID)
fn valid_installation_id(id: &str) -> bool {
    (8..=64).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

#[get("")]
pub async fn get_presence(pool: web::Data<DbPool>, claims: Claims) -> impl Responder {
    let Ok(user_id) = claims.sub.parse::<i32>() else {
        return HttpResponse::BadRequest().body("Invalid user ID");
    };
    let Ok(mut conn) = pool.get() else {
        return HttpResponse::InternalServerError().body("Database connection error");
    };
    let zone = crate::zones::of_user(&mut conn, user_id);
    let rows: Vec<(String, String, bool, NaiveDateTime)> = match phones::table
        .filter(phones::user_id.eq(user_id))
        .order(phones::id.asc())
        .select((
            phones::installation_id,
            phones::name,
            phones::at_home,
            phones::seen_at,
        ))
        .load(&mut conn)
    {
        Ok(rows) => rows,
        Err(_) => return HttpResponse::InternalServerError().body("Error loading phones"),
    };
    let now = crate::time::now_naive();
    let phones: Vec<PhoneResponse> = rows
        .into_iter()
        .map(|(installation_id, name, at_home, seen_at)| PhoneResponse {
            installation_id,
            name,
            at_home,
            seen_at: zone.to_local(seen_at),
            silent: is_silent(seen_at, now),
        })
        .collect();
    HttpResponse::Ok().json(PresenceResponse {
        nobody_home: !phones.is_empty() && phones.iter().all(|p| !p.at_home),
        phones,
    })
}

/// Registers the phone, or renames it when it already was
#[put("/phones/{installation_id}")]
pub async fn register_phone(
    pool: web::Data<DbPool>,
    claims: Claims,
    path: web::Path<String>,
    body: web::Json<RegisterPhoneRequest>,
) -> impl Responder {
    let Ok(user_id) = claims.sub.parse::<i32>() else {
        return HttpResponse::BadRequest().body("Invalid user ID");
    };
    let id = path.into_inner();
    let name: String = body.name.trim().chars().take(MAX_NAME_CHARS).collect();
    if !valid_installation_id(&id) || name.is_empty() {
        return HttpResponse::BadRequest().body("Invalid phone");
    }
    let Ok(mut conn) = pool.get() else {
        return HttpResponse::InternalServerError().body("Database connection error");
    };
    let others: i64 = phones::table
        .filter(phones::user_id.eq(user_id))
        .filter(phones::installation_id.ne(&id))
        .count()
        .get_result(&mut conn)
        .unwrap_or(0);
    if others >= MAX_PHONES {
        return HttpResponse::Conflict().body(format!("At most {} phones", MAX_PHONES));
    }
    let now = crate::time::now_naive();
    let state = (
        phones::name.eq(&name),
        phones::at_home.eq(body.at_home),
        phones::seen_at.eq(now),
        phones::away_since.eq((!body.at_home).then_some(now)),
    );
    match diesel::insert_into(phones::table)
        .values((
            phones::user_id.eq(user_id),
            phones::installation_id.eq(&id),
            state,
        ))
        .on_conflict((phones::user_id, phones::installation_id))
        .do_update()
        .set(state)
        .execute(&mut conn)
    {
        Ok(_) => HttpResponse::NoContent().finish(),
        Err(_) => HttpResponse::InternalServerError().body("Error saving phone"),
    }
}

/// The phone arrived or left (or says it is still there). The cron pauses or
/// resumes the rules within a minute. 404 when somebody removed the phone:
/// it must not come back by itself.
#[post("/phones/{installation_id}/state")]
pub async fn report_phone(
    pool: web::Data<DbPool>,
    claims: Claims,
    path: web::Path<String>,
    body: web::Json<PhoneStateRequest>,
) -> impl Responder {
    let Ok(user_id) = claims.sub.parse::<i32>() else {
        return HttpResponse::BadRequest().body("Invalid user ID");
    };
    let Ok(mut conn) = pool.get() else {
        return HttpResponse::InternalServerError().body("Database connection error");
    };
    let id = path.into_inner();
    let now = crate::time::now_naive();
    let phone = phones::table
        .filter(phones::user_id.eq(user_id))
        .filter(phones::installation_id.eq(&id));
    // "Still away" keeps the time it left
    let since = if body.at_home {
        diesel::update(phone)
            .set(phones::away_since.eq(None::<NaiveDateTime>))
            .execute(&mut conn)
    } else {
        diesel::update(phone.filter(phones::away_since.is_null()))
            .set(phones::away_since.eq(now))
            .execute(&mut conn)
    };
    if since.is_err() {
        return HttpResponse::InternalServerError().body("Error saving phone");
    }
    match diesel::update(phone)
        .set((phones::at_home.eq(body.at_home), phones::seen_at.eq(now)))
        .execute(&mut conn)
    {
        Ok(0) => HttpResponse::NotFound().body("Phone not registered"),
        Ok(_) => HttpResponse::NoContent().finish(),
        Err(_) => HttpResponse::InternalServerError().body("Error saving phone"),
    }
}

#[delete("/phones/{installation_id}")]
pub async fn delete_phone(
    pool: web::Data<DbPool>,
    claims: Claims,
    path: web::Path<String>,
) -> impl Responder {
    let Ok(user_id) = claims.sub.parse::<i32>() else {
        return HttpResponse::BadRequest().body("Invalid user ID");
    };
    let Ok(mut conn) = pool.get() else {
        return HttpResponse::InternalServerError().body("Database connection error");
    };
    match diesel::delete(
        phones::table
            .filter(phones::user_id.eq(user_id))
            .filter(phones::installation_id.eq(path.into_inner())),
    )
    .execute(&mut conn)
    {
        Ok(_) => HttpResponse::NoContent().finish(),
        Err(_) => HttpResponse::InternalServerError().body("Error removing phone"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_silent() {
        let seen = chrono::NaiveDate::from_ymd_opt(2026, 12, 29)
            .unwrap()
            .and_hms_opt(8, 0, 0)
            .unwrap();
        assert!(!is_silent(seen, seen));
        assert!(!is_silent(seen, seen + Duration::hours(23)));
        assert!(is_silent(seen, seen + Duration::hours(24)));
    }

    #[test]
    fn test_valid_installation_id() {
        assert!(valid_installation_id(
            "0f8fad5b-d9cb-469f-a165-70867728950e"
        ));
        assert!(!valid_installation_id("short"));
        assert!(!valid_installation_id("with spaces and/slash"));
        assert!(!valid_installation_id(&"a".repeat(65)));
    }
}
