//! The user's homes, and the people each one is shared with

use crate::{
    db::DbPool,
    schema::{devices, home_members, homes, users},
    services::{
        auth::Claims,
        homes::{self as service, HomeAccess, JoinError},
    },
};
use actix_web::{HttpResponse, Responder, delete, get, post, put, web};
use chrono::NaiveDateTime;
use diesel::prelude::*;
use serde::{Deserialize, Serialize};

const MAX_HOMES: i64 = 5;
const MAX_NAME_CHARS: usize = 40;

#[derive(Serialize)]
pub struct MemberResponse {
    pub user_id: i32,
    pub username: String,
}

#[derive(Serialize)]
pub struct HomeResponse {
    pub id: i32,
    /// Empty: "my home", in the app's language
    pub name: String,
    pub is_owner: bool,
    pub owner: String,
    pub zone: String,
    pub devices: i64,
    /// The people it is shared with, without the owner
    pub members: Vec<MemberResponse>,
}

#[derive(Deserialize)]
pub struct HomeRequest {
    pub name: String,
}

#[derive(Deserialize)]
pub struct JoinRequest {
    pub code: String,
}

#[derive(Serialize)]
pub struct InviteResponse {
    pub code: String,
    /// In the home's local time
    pub expires_at: NaiveDateTime,
}

fn valid_name(name: &str) -> Option<&str> {
    let name = name.trim();
    (!name.is_empty() && name.chars().count() <= MAX_NAME_CHARS).then_some(name)
}

/// The user's homes: theirs first, then the ones shared with them
fn homes_of(conn: &mut PgConnection, user_id: i32) -> QueryResult<Vec<HomeResponse>> {
    let shared = home_members::table
        .filter(home_members::user_id.eq(user_id))
        .select(home_members::home_id);
    let rows: Vec<(i32, String, i32, String, String)> = homes::table
        .inner_join(users::table)
        .filter(homes::owner_id.eq(user_id).or(homes::id.eq_any(shared)))
        .order(homes::id.asc())
        .select((
            homes::id,
            homes::name,
            homes::owner_id,
            users::username,
            homes::zone,
        ))
        .load(conn)?;
    let ids: Vec<i32> = rows.iter().map(|row| row.0).collect();
    let members: Vec<(i32, i32, String)> = home_members::table
        .inner_join(users::table)
        .filter(home_members::home_id.eq_any(&ids))
        .order(home_members::joined_at.asc())
        .select((home_members::home_id, users::id, users::username))
        .load(conn)?;
    let devices: Vec<(i32, i64)> = devices::table
        .filter(devices::home_id.eq_any(&ids))
        .group_by(devices::home_id)
        .select((devices::home_id, diesel::dsl::count_star()))
        .load(conn)?;
    let mut homes: Vec<HomeResponse> = rows
        .into_iter()
        .map(|(id, name, owner_id, owner, zone)| HomeResponse {
            id,
            name,
            is_owner: owner_id == user_id,
            owner,
            zone,
            devices: devices.iter().find(|d| d.0 == id).map_or(0, |d| d.1),
            members: members
                .iter()
                .filter(|m| m.0 == id)
                .map(|(_, user_id, username)| MemberResponse {
                    user_id: *user_id,
                    username: username.clone(),
                })
                .collect(),
        })
        .collect();
    homes.sort_by_key(|home| !home.is_owner);
    Ok(homes)
}

/// The access to a home named in the path
fn home_in_path(
    conn: &mut PgConnection,
    claims: &Claims,
    home_id: i32,
) -> Result<HomeAccess, HttpResponse> {
    let user_id = claims
        .sub
        .parse()
        .map_err(|_| HttpResponse::BadRequest().body("Invalid user ID"))?;
    match service::access(conn, user_id, home_id) {
        Ok(Some(home)) => Ok(home),
        Ok(None) => Err(HttpResponse::NotFound().body("Home not found")),
        Err(_) => Err(HttpResponse::InternalServerError().body("Error loading the home")),
    }
}

/// The same, for what only its owner can do
fn own_home_in_path(
    conn: &mut PgConnection,
    claims: &Claims,
    home_id: i32,
) -> Result<HomeAccess, HttpResponse> {
    let home = home_in_path(conn, claims, home_id)?;
    home.owner_only()?;
    Ok(home)
}

#[get("")]
pub async fn list_homes(pool: web::Data<DbPool>, claims: Claims) -> impl Responder {
    let Ok(user_id) = claims.sub.parse::<i32>() else {
        return HttpResponse::BadRequest().body("Invalid user ID");
    };
    let Ok(mut conn) = pool.get() else {
        return HttpResponse::InternalServerError().body("Database connection error");
    };
    match homes_of(&mut conn, user_id) {
        Ok(homes) => HttpResponse::Ok().json(homes),
        Err(_) => HttpResponse::InternalServerError().body("Error loading homes"),
    }
}

/// Another home, with the zone and tariff of the first one until they change them
#[post("")]
pub async fn create_home(
    pool: web::Data<DbPool>,
    claims: Claims,
    body: web::Json<HomeRequest>,
) -> impl Responder {
    let Ok(user_id) = claims.sub.parse::<i32>() else {
        return HttpResponse::BadRequest().body("Invalid user ID");
    };
    let Some(name) = valid_name(&body.name) else {
        return HttpResponse::BadRequest().body("Invalid name");
    };
    let Ok(mut conn) = pool.get() else {
        return HttpResponse::InternalServerError().body("Database connection error");
    };
    let owned: Vec<(String, String, f64)> = homes::table
        .filter(homes::owner_id.eq(user_id))
        .order(homes::id.asc())
        .select((homes::zone, homes::tariff, homes::tariff_margin))
        .load(&mut conn)
        .unwrap_or_default();
    if owned.len() as i64 >= MAX_HOMES {
        return HttpResponse::Conflict().body(format!("At most {} homes", MAX_HOMES));
    }
    let Some((zone, tariff, margin)) = owned.first() else {
        return HttpResponse::InternalServerError().body("Error loading homes");
    };
    let created: QueryResult<i32> = diesel::insert_into(homes::table)
        .values((
            homes::owner_id.eq(user_id),
            homes::name.eq(name),
            homes::zone.eq(zone),
            homes::tariff.eq(tariff),
            homes::tariff_margin.eq(margin),
        ))
        .returning(homes::id)
        .get_result(&mut conn);
    match created {
        Ok(id) => HttpResponse::Created().json(serde_json::json!({"id": id})),
        Err(_) => HttpResponse::InternalServerError().body("Error saving the home"),
    }
}

#[put("/{home_id}")]
pub async fn rename_home(
    pool: web::Data<DbPool>,
    claims: Claims,
    path: web::Path<i32>,
    body: web::Json<HomeRequest>,
) -> impl Responder {
    let Some(name) = valid_name(&body.name) else {
        return HttpResponse::BadRequest().body("Invalid name");
    };
    let Ok(mut conn) = pool.get() else {
        return HttpResponse::InternalServerError().body("Database connection error");
    };
    let home = match own_home_in_path(&mut conn, &claims, path.into_inner()) {
        Ok(home) => home,
        Err(response) => return response,
    };
    match diesel::update(homes::table.find(home.home_id))
        .set(homes::name.eq(name))
        .execute(&mut conn)
    {
        Ok(_) => HttpResponse::NoContent().finish(),
        Err(_) => HttpResponse::InternalServerError().body("Error saving the home"),
    }
}

/// Deletes an empty home: its devices have to be moved to another one first,
/// so no rule is lost by accident. The last one cannot be deleted.
#[delete("/{home_id}")]
pub async fn delete_home(
    pool: web::Data<DbPool>,
    claims: Claims,
    path: web::Path<i32>,
) -> impl Responder {
    let Ok(mut conn) = pool.get() else {
        return HttpResponse::InternalServerError().body("Database connection error");
    };
    let home = match own_home_in_path(&mut conn, &claims, path.into_inner()) {
        Ok(home) => home,
        Err(response) => return response,
    };
    let deleted = conn.transaction(|conn| {
        // Locked, so two deletions at once cannot leave the user without a home
        let owned: Vec<i32> = homes::table
            .filter(homes::owner_id.eq(home.owner_id))
            .select(homes::id)
            .for_update()
            .load(conn)?;
        let devices: i64 = devices::table
            .filter(devices::home_id.eq(home.home_id))
            .count()
            .get_result(conn)?;
        if owned.len() < 2 || devices > 0 {
            return Ok(false);
        }
        diesel::delete(homes::table.find(home.home_id)).execute(conn)?;
        QueryResult::Ok(true)
    });
    match deleted {
        Ok(true) => HttpResponse::NoContent().finish(),
        Ok(false) => HttpResponse::Conflict().body("The home has devices or is the only one"),
        Err(_) => HttpResponse::InternalServerError().body("Error deleting the home"),
    }
}

/// A code for somebody to join the home. The previous one stops working.
#[post("/{home_id}/invites")]
pub async fn create_invite(
    pool: web::Data<DbPool>,
    claims: Claims,
    path: web::Path<i32>,
) -> impl Responder {
    let Ok(mut conn) = pool.get() else {
        return HttpResponse::InternalServerError().body("Database connection error");
    };
    let home = match own_home_in_path(&mut conn, &claims, path.into_inner()) {
        Ok(home) => home,
        Err(response) => return response,
    };
    let zone = crate::zones::of_home(&mut conn, home.home_id);
    match service::create_invite(&mut conn, home.home_id) {
        Ok((code, expires_at)) => HttpResponse::Created().json(InviteResponse {
            code,
            expires_at: zone.to_local(expires_at),
        }),
        Err(_) => HttpResponse::InternalServerError().body("Error creating the invitation"),
    }
}

#[post("/join")]
pub async fn join_home(
    pool: web::Data<DbPool>,
    claims: Claims,
    body: web::Json<JoinRequest>,
) -> impl Responder {
    let Ok(user_id) = claims.sub.parse::<i32>() else {
        return HttpResponse::BadRequest().body("Invalid user ID");
    };
    if !crate::services::rate_limit::JOIN.allow(&claims.sub) {
        return crate::services::rate_limit::too_many();
    }
    let Ok(mut conn) = pool.get() else {
        return HttpResponse::InternalServerError().body("Database connection error");
    };
    match service::join(&mut conn, user_id, &body.code) {
        Ok(id) => HttpResponse::Ok().json(serde_json::json!({"id": id})),
        Err(JoinError::BadCode) => HttpResponse::NotFound().body("Wrong or expired code"),
        Err(JoinError::AlreadyIn) => HttpResponse::Conflict().body("Already in this home"),
        Err(JoinError::Full) => HttpResponse::Conflict().body("The home is full"),
        Err(JoinError::Database) => {
            HttpResponse::InternalServerError().body("Error joining the home")
        }
    }
}

/// The owner takes somebody out, or a member leaves
#[delete("/{home_id}/members/{user_id}")]
pub async fn remove_member(
    pool: web::Data<DbPool>,
    claims: Claims,
    path: web::Path<(i32, i32)>,
) -> impl Responder {
    let (home_id, member) = path.into_inner();
    let Ok(mut conn) = pool.get() else {
        return HttpResponse::InternalServerError().body("Database connection error");
    };
    let home = match home_in_path(&mut conn, &claims, home_id) {
        Ok(home) => home,
        Err(response) => return response,
    };
    if home.user_id != member
        && let Err(response) = home.owner_only()
    {
        return response;
    }
    match service::remove_member(&mut conn, home_id, member) {
        Ok(true) => HttpResponse::NoContent().finish(),
        Ok(false) => HttpResponse::NotFound().body("Not in this home"),
        Err(_) => HttpResponse::InternalServerError().body("Error removing the member"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_valid_name() {
        assert_eq!(valid_name("  Casa  "), Some("Casa"));
        assert_eq!(valid_name("   "), None);
        assert!(valid_name(&"à".repeat(40)).is_some());
        assert!(valid_name(&"à".repeat(41)).is_none());
    }

    /// A home shared with somebody, from the invitation until they leave. Needs
    /// an empty database: TEST_DATABASE_URL=... cargo test -- --ignored
    #[actix_web::test]
    #[ignore = "needs TEST_DATABASE_URL"]
    async fn test_shared_homes() {
        use crate::integrations::ProviderRegistry;
        use crate::schema::{automation_rules, user_integrations};
        use crate::services::{auth::create_jwt, homes::HEADER, rule_assistant::DailyLimit};
        use actix_web::{App, test};
        use serde_json::{Value, json};

        let pool = crate::db::init_pool(&std::env::var("TEST_DATABASE_URL").unwrap());
        let mut conn = pool.get().unwrap();
        diesel::delete(users::table).execute(&mut conn).unwrap();
        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(pool.clone()))
                .app_data(web::Data::new(ProviderRegistry::new()))
                .app_data(web::Data::from(
                    crate::services::live_state::LiveState::new(
                        pool.clone(),
                        ProviderRegistry::new(),
                    ),
                ))
                .app_data(web::Data::new(DailyLimit::default()))
                .configure(crate::api::config),
        )
        .await;
        // (status, body) of a request; home 0 sends no header, like the old apps
        let call = async |method: &str, user: i32, home: i32, path: &str, body: Value| {
            let mut req = test::TestRequest::default()
                .method(method.parse().unwrap())
                .uri(path)
                .peer_addr("127.0.0.1:1".parse().unwrap())
                .insert_header((
                    "Authorization",
                    format!("Bearer {}", create_jwt(user, 0).unwrap()),
                ));
            if home != 0 {
                req = req.insert_header((HEADER, home.to_string()));
            }
            let response = match test::try_call_service(&app, req.set_json(body).to_request()).await
            {
                Ok(response) => response,
                Err(e) => return (e.as_response_error().status_code().as_u16(), Value::Null),
            };
            let status = response.status().as_u16();
            let bytes = test::read_body(response).await;
            (
                status,
                serde_json::from_slice(&bytes).unwrap_or(Value::Null),
            )
        };
        let register = async |name: &str| -> i32 {
            let body = json!({"username": name, "password": "12345678"});
            let (status, user) = call("POST", 0, 0, "/api/auth/register", body).await;
            assert_eq!(status, 200);
            user["id"].as_i64().unwrap() as i32
        };
        let (anna, berta, carla) = (
            register("anna").await,
            register("berta").await,
            register("carla").await,
        );
        let no = json!(null);
        let homes = async |user: i32| call("GET", user, 0, "/api/homes", json!(null)).await.1;
        let id = |home: &Value| home["id"].as_i64().unwrap() as i32;

        // Everybody starts with a home; Anna makes another one
        let flat = id(&homes(anna).await[0]);
        let own_berta = id(&homes(berta).await[0]);
        let (status, beach) = call("POST", anna, 0, "/api/homes", json!({"name": "Platja"})).await;
        assert_eq!(status, 201);
        let beach = id(&beach);

        // One plug in the flat, with a rule
        let integration: i32 = diesel::insert_into(user_integrations::table)
            .values((
                user_integrations::user_id.eq(anna),
                user_integrations::provider_name.eq("fake"),
                user_integrations::credentials_json.eq("{}"),
            ))
            .returning(user_integrations::id)
            .get_result(&mut conn)
            .unwrap();
        let device: i32 = diesel::insert_into(devices::table)
            .values((
                devices::integration_id.eq(integration),
                devices::home_id.eq(flat),
                devices::external_id.eq("plug"),
                devices::name.eq("Plug"),
                devices::device_type.eq("switch"),
            ))
            .returning(devices::id)
            .get_result(&mut conn)
            .unwrap();
        let rule = json!({"device_id": device, "name": "Rule", "rule_type": "cheapest_hours",
            "action": "turn_on", "config": {"cheapest_hours": 2}});

        // Nobody else sees the flat, nor its things by their id
        for (method, path) in [
            ("GET", "/api/devices".to_string()),
            ("GET", "/api/rules".to_string()),
            ("GET", "/api/presence".to_string()),
            ("GET", "/api/auth/me".to_string()),
            ("GET", format!("/api/devices/{device}/history")),
        ] {
            assert_eq!(
                call(method, berta, flat, &path, no.clone()).await.0,
                404,
                "{path}"
            );
        }
        assert_eq!(
            call("POST", berta, 0, "/api/rules", rule.clone()).await.0,
            404
        );
        let control = format!("/api/devices/{device}/control");
        let on = json!({"action": "turn_on"});
        assert_eq!(call("POST", berta, 0, &control, on.clone()).await.0, 404);
        let invites = format!("/api/homes/{flat}/invites");
        assert_eq!(call("POST", berta, 0, &invites, no.clone()).await.0, 404);

        // Only the last code works, once, however it is typed
        let old = call("POST", anna, 0, &invites, no.clone()).await.1["code"].clone();
        let (status, invite) = call("POST", anna, 0, &invites, no.clone()).await;
        assert_eq!(status, 201);
        let code = invite["code"].as_str().unwrap().to_lowercase();
        let join = async |user: i32, code: &str| {
            call("POST", user, 0, "/api/homes/join", json!({"code": code}))
                .await
                .0
        };
        assert_eq!(join(berta, old.as_str().unwrap()).await, 404);
        assert_eq!(join(anna, &code).await, 409); // her own home: the code is not spent
        assert_eq!(
            join(berta, &format!("{}-{}", &code[..4], &code[4..])).await,
            200
        );
        assert_eq!(join(carla, &code).await, 404);

        // Berta uses the flat, and only the flat
        let list = homes(berta).await;
        assert_eq!(list.as_array().unwrap().len(), 2);
        assert_eq!(id(&list[0]), own_berta);
        assert_eq!((id(&list[1]), &list[1]["is_owner"]), (flat, &json!(false)));
        assert_eq!(
            call("GET", berta, beach, "/api/devices", no.clone())
                .await
                .0,
            404
        );
        let (status, seen) = call("GET", berta, flat, "/api/devices", no.clone()).await;
        assert_eq!((status, seen.as_array().unwrap().len()), (200, 1));
        let (status, created) = call("POST", berta, flat, "/api/rules", rule.clone()).await;
        assert_eq!(status, 201);
        let rule_id = created["id"].as_i64().unwrap() as i32;
        // The old apps, without the header, see their own home
        let (_, own) = call("GET", berta, 0, "/api/devices", no.clone()).await;
        assert_eq!(own, json!([]));
        let (_, seen) = call("GET", anna, 0, "/api/rules", no.clone()).await;
        assert_eq!(seen.as_array().unwrap().len(), 1);

        // What only the owner does
        let zone = json!({"zone": "canarias"});
        let update = format!("/api/devices/{device}");
        let to_beach = json!({"home_id": beach});
        for (method, path, body) in [
            ("PUT", "/api/auth/zone".to_string(), zone.clone()),
            ("PUT", format!("/api/homes/{flat}"), json!({"name": "Meva"})),
            ("DELETE", format!("/api/homes/{flat}"), no.clone()),
            ("POST", invites.clone(), no.clone()),
            ("DELETE", update.clone(), no.clone()),
            ("POST", update.clone(), to_beach.clone()),
            (
                "DELETE",
                format!("/api/homes/{flat}/members/{carla}"),
                no.clone(),
            ),
        ] {
            assert_eq!(
                call(method, berta, flat, &path, body).await.0,
                403,
                "{path}"
            );
        }

        // Both phones count for the flat; each removes theirs, the owner any
        let phone = json!({"name": "Phone", "at_home": false});
        let path = |name: &str| format!("/api/presence/phones/{name}");
        for (user, name) in [(anna, "phone-anna"), (berta, "phone-berta")] {
            assert_eq!(
                call("PUT", user, flat, &path(name), phone.clone()).await.0,
                204
            );
        }
        let presence = async |user: i32| {
            call("GET", user, flat, "/api/presence", json!(null))
                .await
                .1
        };
        assert_eq!(presence(berta).await["nobody_home"], true);
        let state = format!("{}/state", path("phone-berta"));
        let back = json!({"at_home": true});
        assert_eq!(call("POST", berta, flat, &state, back.clone()).await.0, 204);
        let seen = presence(berta).await;
        assert_eq!(seen["nobody_home"], false);
        let removable: Vec<&Value> = seen["phones"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| &p["removable"])
            .collect();
        assert_eq!(removable, [false, true]);
        call("DELETE", berta, flat, &path("phone-anna"), no.clone()).await;
        assert_eq!(presence(anna).await["phones"].as_array().unwrap().len(), 2);

        // The owner's plan covers the home; the free rules are per owner
        let me = async |user: i32, home: i32| {
            call("GET", user, home, "/api/auth/me", json!(null)).await.1
        };
        diesel::update(users::table.find(anna))
            .set(users::is_premium.eq(true))
            .execute(&mut conn)
            .unwrap();
        assert_eq!(me(berta, flat).await["is_premium"], true);
        assert_eq!(me(berta, 0).await["is_premium"], false);

        // The zone is the home's
        assert_eq!(
            call("PUT", anna, beach, "/api/auth/zone", zone).await.0,
            200
        );
        assert_eq!(me(anna, beach).await["zone"], "canarias");
        assert_eq!(me(anna, flat).await["zone"], "peninsula");

        // The plug moves with its rule, and only then can the flat be deleted
        assert_eq!(
            call("DELETE", anna, 0, &format!("/api/homes/{flat}"), no.clone())
                .await
                .0,
            409
        );
        assert_eq!(
            call("POST", anna, flat, &update, json!({"home_id": own_berta}))
                .await
                .0,
            404
        );
        assert_eq!(call("POST", anna, flat, &update, to_beach).await.0, 200);
        let rule_home: i32 = automation_rules::table
            .find(rule_id)
            .select(automation_rules::home_id)
            .first(&mut conn)
            .unwrap();
        assert_eq!(rule_home, beach);

        // Berta leaves, and her phone with her
        let member = format!("/api/homes/{flat}/members/{berta}");
        assert_eq!(call("DELETE", berta, 0, &member, no.clone()).await.0, 204);
        assert_eq!(
            call("GET", berta, flat, "/api/rules", no.clone()).await.0,
            404
        );
        assert_eq!(call("POST", berta, flat, &state, back).await.0, 404);
        assert_eq!(presence(anna).await["phones"].as_array().unwrap().len(), 1);

        assert_eq!(
            call("DELETE", anna, 0, &format!("/api/homes/{flat}"), no.clone())
                .await
                .0,
            204
        );
        assert_eq!(
            call("DELETE", anna, 0, &format!("/api/homes/{beach}"), no)
                .await
                .0,
            409
        );
    }
}
