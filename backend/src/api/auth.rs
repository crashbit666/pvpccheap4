use crate::{
    db::DbPool,
    integrations::ProviderRegistry,
    lang::Lang,
    models::User,
    schema::{automation_rules, devices, homes, user_integrations, users},
    services::auth::{self, Claims},
    services::rate_limit,
    services::{
        homes::HomeAccess,
        mailer, premium,
        schedule_computation::ScheduleComputationService,
        tariff::{Kind as TariffKind, Tariff},
        user_tokens,
    },
};
use actix_web::{HttpRequest, HttpResponse, Responder, delete, get, post, put, web};
use diesel::prelude::*;
use serde::Deserialize;

#[derive(Deserialize)]
pub struct AuthRequest {
    pub username: String,
    pub password: String,
    /// To recover the password; optional so older apps can still register
    #[serde(default)]
    pub email: Option<String>,
}

/// Enough to catch typos; the verification email does the rest
fn valid_email(email: &str) -> bool {
    let Some((local, domain)) = email.split_once('@') else {
        return false;
    };
    email.len() <= 254
        && !local.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !email
            .chars()
            .any(|c| c.is_whitespace() || c == '<' || c == '>')
        && !domain.contains('@')
}

/// Whether another account already uses this address
fn email_taken(conn: &mut PgConnection, email: &str, except_user: Option<i32>) -> bool {
    users::table
        .filter(
            diesel::dsl::sql::<diesel::sql_types::Bool>("lower(email) = lower(")
                .bind::<diesel::sql_types::Text, _>(email)
                .sql(")"),
        )
        .filter(users::id.ne(except_user.unwrap_or(-1)))
        .select(users::id)
        .first::<i32>(conn)
        .is_ok()
}

/// Sends the link that verifies `email`. Errors are logged: the account
/// works without it, and the user can ask again.
async fn send_verification(pool: &DbPool, user_id: i32, email: &str, lang: Lang) -> bool {
    if !mailer::is_configured() {
        log::warn!("Email not configured: no verification for user {}", user_id);
        return false;
    }
    let token = {
        let Ok(mut conn) = pool.get() else {
            return false;
        };
        let _ = user_tokens::invalidate(&mut conn, user_id, user_tokens::VERIFY_EMAIL);
        match user_tokens::create(
            &mut conn,
            user_id,
            user_tokens::VERIFY_EMAIL,
            email,
            chrono::Duration::days(2),
        ) {
            Ok(t) => t,
            Err(e) => {
                log::warn!("Could not create a verification token: {}", e);
                return false;
            }
        }
    };
    let Some(link) = mailer::public_link(&format!(
        "verificar-correu?token={}&lang={}",
        token,
        lang.code()
    )) else {
        return false;
    };
    let (subject, text) = verification_email(lang, &link);
    match mailer::send(email, subject, &text).await {
        Ok(()) => true,
        Err(e) => {
            log::warn!(
                "Could not send the verification email of user {}: {}",
                user_id,
                e
            );
            false
        }
    }
}

/// Subject and text of the email that verifies the address
fn verification_email(lang: Lang, link: &str) -> (&'static str, String) {
    match lang {
        Lang::Ca => (
            "Confirma el teu correu",
            format!(
                "Hola,\n\nPer confirmar que aquest és el correu del teu compte de PVPC Cheap, obre aquest enllaç:\n\n{link}\n\n\
                 Serveix per recuperar la contrasenya si mai l'oblides. Caduca d'aquí a 2 dies.\n\n\
                 Si no has estat tu, no cal que facis res.\n"
            ),
        ),
        Lang::Es => (
            "Confirma tu correo",
            format!(
                "Hola:\n\nPara confirmar que este es el correo de tu cuenta de PVPC Cheap, abre este enlace:\n\n{link}\n\n\
                 Sirve para recuperar la contraseña si alguna vez la olvidas. Caduca en 2 días.\n\n\
                 Si no has sido tú, no tienes que hacer nada.\n"
            ),
        ),
        Lang::En => (
            "Confirm your email",
            format!(
                "Hi,\n\nTo confirm this is the email of your PVPC Cheap account, open this link:\n\n{link}\n\n\
                 It lets you recover your password if you ever forget it. It expires in 2 days.\n\n\
                 If it wasn't you, you don't need to do anything.\n"
            ),
        ),
    }
}

/// Subject and text of the email with the link to set a new password
fn reset_email(lang: Lang, username: &str, link: &str) -> (&'static str, String) {
    match lang {
        Lang::Ca => (
            "Canvia la contrasenya",
            format!(
                "Hola, {username},\n\nHas demanat canviar la contrasenya del teu compte de PVPC Cheap. Obre aquest enllaç per posar-ne una de nova:\n\n{link}\n\n\
                 Caduca d'aquí a una hora i només es pot fer servir un cop.\n\n\
                 Si no ho has demanat tu, no cal que facis res: la contrasenya no canviarà.\n"
            ),
        ),
        Lang::Es => (
            "Cambia la contraseña",
            format!(
                "Hola, {username}:\n\nHas pedido cambiar la contraseña de tu cuenta de PVPC Cheap. Abre este enlace para poner una nueva:\n\n{link}\n\n\
                 Caduca en una hora y solo se puede usar una vez.\n\n\
                 Si no lo has pedido tú, no tienes que hacer nada: la contraseña no cambiará.\n"
            ),
        ),
        Lang::En => (
            "Change your password",
            format!(
                "Hi {username},\n\nYou asked to change the password of your PVPC Cheap account. Open this link to set a new one:\n\n{link}\n\n\
                 It expires in one hour and can only be used once.\n\n\
                 If you didn't ask for it, you don't need to do anything: your password won't change.\n"
            ),
        ),
    }
}

pub const MIN_PASSWORD_LEN: usize = 8;
pub const MAX_USERNAME_LEN: usize = 64;
/// Hashing is slow on purpose: nobody gets to make it hash a megabyte
pub const MAX_PASSWORD_BYTES: usize = 1024;

fn password_too_short(password: &str) -> bool {
    password.chars().count() < MIN_PASSWORD_LEN
}

#[post("/register")]
pub async fn register(
    req: HttpRequest,
    pool: web::Data<DbPool>,
    item: web::Json<AuthRequest>,
) -> impl Responder {
    if item.username.trim().is_empty() {
        return HttpResponse::BadRequest().body("Username is required");
    }
    if item.username.chars().count() > MAX_USERNAME_LEN || item.password.len() > MAX_PASSWORD_BYTES
    {
        return HttpResponse::BadRequest().body("Username or password too long");
    }
    if !rate_limit::REGISTER.allow(&rate_limit::client_ip(&req)) {
        return rate_limit::too_many();
    }
    if password_too_short(&item.password) {
        return HttpResponse::BadRequest().body(format!(
            "Password must have at least {} characters",
            MIN_PASSWORD_LEN
        ));
    }
    let email = item
        .email
        .as_deref()
        .map(str::trim)
        .filter(|e| !e.is_empty());
    if email.is_some_and(|e| !valid_email(e)) {
        return HttpResponse::BadRequest().body("Invalid email");
    }
    let Ok(mut conn) = pool.get() else {
        return HttpResponse::ServiceUnavailable().body("Try again in a moment");
    };
    if email.is_some_and(|e| email_taken(&mut conn, e, None)) {
        return HttpResponse::Conflict().body("Email already in use");
    }

    // Hash password
    let hashed = match auth::hash_password(&item.password) {
        Ok(h) => h,
        Err(_) => return HttpResponse::InternalServerError().body("Error hashing password"),
    };

    // Insert user, with their home
    let new_user = conn.transaction(|conn| {
        let user = diesel::insert_into(users::table)
            .values((
                users::username.eq(&item.username),
                users::password_hash.eq(&hashed),
                users::email.eq(email),
            ))
            .get_result::<User>(conn)?;
        diesel::insert_into(homes::table)
            .values(homes::owner_id.eq(user.id))
            .execute(conn)?;
        QueryResult::Ok(user)
    });

    match new_user {
        Ok(user) => {
            drop(conn);
            if let Some(email) = email {
                send_verification(&pool, user.id, email, Lang::of(&req)).await;
            }
            HttpResponse::Ok().json(serde_json::json!({"id": user.id, "username": user.username}))
        }
        Err(_) => HttpResponse::Conflict().body("Username already exists"),
    }
}

#[post("/login")]
pub async fn login(
    req: HttpRequest,
    pool: web::Data<DbPool>,
    item: web::Json<AuthRequest>,
) -> impl Responder {
    let login = item.username.trim();
    if item.username.chars().count() > MAX_USERNAME_LEN || item.password.len() > MAX_PASSWORD_BYTES
    {
        return HttpResponse::Unauthorized().body("Invalid credentials");
    }
    // Guessing is limited from one address and against one account
    if !rate_limit::LOGIN_BY_IP.allow(&rate_limit::client_ip(&req))
        || !rate_limit::LOGIN_BY_NAME.allow(&login.to_lowercase())
    {
        return rate_limit::too_many();
    }
    let Ok(mut conn) = pool.get() else {
        return HttpResponse::ServiceUnavailable().body("Try again in a moment");
    };

    // A verified email first (an unverified one could be anyone's), so that
    // nobody can take somebody's email as a username and get in its way;
    // then the username
    let by_email = if valid_email(login) {
        users::table
            .filter(users::email_verified.eq(true))
            .filter(
                diesel::dsl::sql::<diesel::sql_types::Bool>("lower(email) = lower(")
                    .bind::<diesel::sql_types::Text, _>(login)
                    .sql(")"),
            )
            .first::<User>(&mut conn)
            .ok()
    } else {
        None
    };
    let user_result = match by_email {
        Some(user) => Ok(user),
        None => users::table
            .filter(users::username.eq(&item.username))
            .first::<User>(&mut conn),
    };

    match user_result {
        Ok(user) => {
            // Verify password
            match auth::verify_password(&item.password, &user.password_hash) {
                Ok(true) => {
                    // Generate JWT
                    match auth::create_jwt(user.id, user.token_version) {
                        Ok(token) => HttpResponse::Ok().json(serde_json::json!({"token": token})),
                        Err(_) => HttpResponse::InternalServerError().body("Error creating token"),
                    }
                }
                _ => HttpResponse::Unauthorized().body("Invalid credentials"),
            }
        }
        Err(_) => HttpResponse::Unauthorized().body("Invalid credentials"),
    }
}

/// The logged-in user and what their plan unlocks
#[get("/me")]
pub async fn me(pool: web::Data<DbPool>, home: HomeAccess) -> impl Responder {
    let Ok(mut conn) = pool.get() else {
        return HttpResponse::InternalServerError().body("Database connection error");
    };
    let tariff = Tariff::of_home(&mut conn, home.home_id);
    // The owner's plan covers everybody in the home
    let owner = users::table.find(home.owner_id).first::<User>(&mut conn);
    let now = crate::time::now_naive();
    let is_premium = owner.is_ok_and(|owner| premium::has_premium(&owner, now));
    match users::table.find(home.user_id).first::<User>(&mut conn) {
        Ok(user) => HttpResponse::Ok().json(serde_json::json!({
            "id": user.id,
            "username": user.username,
            // Paid (store) or granted by hand
            "is_premium": is_premium,
            // Only a store subscription still running renews; an expired one
            // would show a past date to a user who has the plan by hand
            "premium_until": user.premium_until
                .filter(|until| *until > now)
                .map(|u| u.to_string()),
            "free_rules": premium::FREE_RULES,
            "home_id": home.home_id,
            "is_home_owner": home.is_owner(),
            "email": user.email,
            "email_verified": user.email_verified,
            "zone": tariff.zone.code,
            "tariff": tariff.kind.as_str(),
            "tariff_margin": tariff.margin,
            "power_kw": tariff.power_kw,
            // Rules written in plain words: paid, and the server needs an API key
            "ai_rules_available": crate::services::rule_assistant::is_configured(),
        })),
        Err(_) => HttpResponse::NotFound().body("User not found"),
    }
}

#[derive(Deserialize)]
pub struct ChangeEmailRequest {
    pub email: String,
    pub password: String,
}

/// Sets the account's email (unverified) and sends the link that verifies
/// it. Sending the same address again resends the link.
#[put("/email")]
pub async fn change_email(
    req: HttpRequest,
    pool: web::Data<DbPool>,
    claims: Claims,
    item: web::Json<ChangeEmailRequest>,
) -> impl Responder {
    let email = item.email.trim();
    if !valid_email(email) {
        return HttpResponse::BadRequest().body("Invalid email");
    }
    let user = {
        let Ok(mut conn) = pool.get() else {
            return HttpResponse::InternalServerError().body("Database connection error");
        };
        let user = match authenticated_user(&mut conn, &claims, &item.password) {
            Ok(u) => u,
            Err(response) => return *response,
        };
        if email_taken(&mut conn, email, Some(user.id)) {
            return HttpResponse::Conflict().body("Email already in use");
        }
        let same = user
            .email
            .as_deref()
            .is_some_and(|e| e.eq_ignore_ascii_case(email));
        if same && user.email_verified {
            return HttpResponse::Ok()
                .json(serde_json::json!({"email": email, "email_verified": true, "sent": false}));
        }
        if !same
            && diesel::update(users::table.find(user.id))
                .set((users::email.eq(email), users::email_verified.eq(false)))
                .execute(&mut conn)
                .is_err()
        {
            return HttpResponse::InternalServerError().body("Error saving email");
        }
        user
    };
    let sent = send_verification(&pool, user.id, email, Lang::of(&req)).await;
    HttpResponse::Ok()
        .json(serde_json::json!({"email": email, "email_verified": false, "sent": sent}))
}

#[derive(Deserialize)]
pub struct ChangeZoneRequest {
    pub zone: String,
    /// crate::services::tariff::Kind; the current one when missing (or the
    /// zone's default when the zone does not offer it)
    pub tariff: Option<String>,
    /// €/kWh the retailer adds to an indexed tariff; the current one when missing
    pub tariff_margin: Option<f64>,
}

/// Where the home is and the tariff it pays: what its rules follow. The
/// rules are rescheduled with it (a zone in another time zone moves them).
#[put("/zone")]
pub async fn change_zone(
    pool: web::Data<DbPool>,
    home: HomeAccess,
    item: web::Json<ChangeZoneRequest>,
) -> impl Responder {
    let Some(zone) = crate::zones::find(&item.zone) else {
        return HttpResponse::BadRequest().body("Unknown zone");
    };
    if let Err(response) = home.owner_only() {
        return response;
    }
    let rule_ids: Vec<i32> = {
        let Ok(mut conn) = pool.get() else {
            return HttpResponse::InternalServerError().body("Database connection error");
        };
        let current = Tariff::of_home(&mut conn, home.home_id);
        let kind = match item.tariff.as_deref().map(TariffKind::parse) {
            Some(Some(kind)) => kind,
            Some(None) => return HttpResponse::BadRequest().body("Unknown tariff"),
            None if Tariff::new(zone, current.kind, 0.0).is_some() => current.kind,
            None => Tariff::default_for(zone).kind,
        };
        let margin = item.tariff_margin.unwrap_or(current.margin);
        let Some(tariff) = Tariff::new(zone, kind, margin) else {
            return HttpResponse::BadRequest()
                .body("Tariff not available in this zone, or margin out of range");
        };
        let saved = diesel::update(homes::table.find(home.home_id))
            .set((
                homes::zone.eq(zone.code),
                homes::tariff.eq(tariff.kind.as_str()),
                homes::tariff_margin.eq(tariff.margin),
            ))
            .execute(&mut conn);
        if saved.is_err() {
            return HttpResponse::InternalServerError().body("Error saving zone");
        }
        automation_rules::table
            .filter(automation_rules::home_id.eq(home.home_id))
            .select(automation_rules::id)
            .load(&mut conn)
            .unwrap_or_default()
    };
    // Their hours were picked with the old prices and clock
    ScheduleComputationService::new(pool.get_ref().clone()).reschedule(&rule_ids);
    let Ok(mut conn) = pool.get() else {
        return HttpResponse::InternalServerError().body("Database connection error");
    };
    let tariff = Tariff::of_home(&mut conn, home.home_id);
    HttpResponse::Ok().json(serde_json::json!({
        "zone": tariff.zone.code,
        "tariff": tariff.kind.as_str(),
        "tariff_margin": tariff.margin,
    }))
}

#[derive(Deserialize)]
pub struct ChangePowerRequest {
    /// kW; null forgets it
    pub power_kw: Option<f64>,
}

/// The contracted power of the home, for the fixed part of its bill
#[put("/power")]
pub async fn change_power(
    pool: web::Data<DbPool>,
    home: HomeAccess,
    item: web::Json<ChangePowerRequest>,
) -> impl Responder {
    if let Err(response) = home.owner_only() {
        return response;
    }
    if item
        .power_kw
        .is_some_and(|kw| !(kw > 0.0 && kw <= crate::services::bill::MAX_POWER_KW))
    {
        return HttpResponse::BadRequest().body("Power out of range");
    }
    let Ok(mut conn) = pool.get() else {
        return HttpResponse::InternalServerError().body("Database connection error");
    };
    match diesel::update(homes::table.find(home.home_id))
        .set(homes::power_kw.eq(item.power_kw))
        .execute(&mut conn)
    {
        Ok(_) => HttpResponse::Ok().json(serde_json::json!({"power_kw": item.power_kw})),
        Err(_) => HttpResponse::InternalServerError().body("Error saving the power"),
    }
}

#[derive(Deserialize)]
pub struct ChangeSocialRequest {
    /// "none", "vulnerable" or "severe"
    pub level: String,
    /// One of crate::services::bill::SOCIAL_LIMITS_KWH
    pub limit_kwh: Option<i32>,
    /// What the home uses in a year, kWh; null when unknown
    pub yearly_kwh: Option<f64>,
}

/// The social bonus of the home: its prices and savings are worked out with
/// the discount
#[put("/social")]
pub async fn change_social(
    pool: web::Data<DbPool>,
    home: HomeAccess,
    item: web::Json<ChangeSocialRequest>,
) -> impl Responder {
    use crate::services::bill::SOCIAL_LIMITS_KWH;
    if let Err(response) = home.owner_only() {
        return response;
    }
    if !["none", "vulnerable", "severe"].contains(&item.level.as_str())
        || item
            .limit_kwh
            .is_some_and(|l| !SOCIAL_LIMITS_KWH.contains(&l))
        || item
            .yearly_kwh
            .is_some_and(|kwh| !(kwh > 0.0 && kwh <= 100_000.0))
    {
        return HttpResponse::BadRequest().body("Invalid social bonus");
    }
    let Ok(mut conn) = pool.get() else {
        return HttpResponse::InternalServerError().body("Database connection error");
    };
    match diesel::update(homes::table.find(home.home_id))
        .set((
            homes::social_bonus.eq(&item.level),
            homes::social_limit_kwh.eq(item.limit_kwh),
            homes::yearly_kwh.eq(item.yearly_kwh),
        ))
        .execute(&mut conn)
    {
        Ok(_) => HttpResponse::Ok().json(serde_json::json!({"level": item.level})),
        Err(_) => HttpResponse::InternalServerError().body("Error saving the social bonus"),
    }
}

#[derive(Deserialize)]
pub struct ForgotPasswordRequest {
    pub email: String,
}

/// A link to set a new password, sent to a verified address. The answer is
/// the same whether the address has an account or not.
#[post("/forgot-password")]
pub async fn forgot_password(
    req: HttpRequest,
    pool: web::Data<DbPool>,
    item: web::Json<ForgotPasswordRequest>,
) -> impl Responder {
    let lang = Lang::of(&req);
    if !mailer::is_configured() {
        return HttpResponse::ServiceUnavailable().body("Email is not configured");
    }
    let email = item.email.trim().to_string();
    if !rate_limit::FORGOT_BY_IP.allow(&rate_limit::client_ip(&req)) {
        return rate_limit::too_many();
    }
    let answer = HttpResponse::Ok().json(serde_json::json!({"ok": true}));
    // Over the limit for one mailbox it answers the same and sends nothing
    if !valid_email(&email) || !rate_limit::FORGOT_BY_EMAIL.allow(&email.to_lowercase()) {
        return answer;
    }
    let token = {
        let Ok(mut conn) = pool.get() else {
            return answer;
        };
        let user: Option<User> = users::table
            .filter(users::email_verified.eq(true))
            .filter(
                diesel::dsl::sql::<diesel::sql_types::Bool>("lower(email) = lower(")
                    .bind::<diesel::sql_types::Text, _>(&email)
                    .sql(")"),
            )
            .first(&mut conn)
            .ok();
        let Some(user) = user else { return answer };
        // One email every few minutes at most
        let now = crate::time::now_naive();
        if user_tokens::last_sent(&mut conn, user.id, user_tokens::RESET_PASSWORD)
            .is_some_and(|at| now - at < chrono::Duration::minutes(2))
        {
            return answer;
        }
        let _ = user_tokens::invalidate(&mut conn, user.id, user_tokens::RESET_PASSWORD);
        match user_tokens::create(
            &mut conn,
            user.id,
            user_tokens::RESET_PASSWORD,
            &email,
            chrono::Duration::hours(1),
        ) {
            Ok(t) => (user, t),
            Err(e) => {
                log::warn!("Could not create a reset token: {}", e);
                return answer;
            }
        }
    };
    let (user, token) = token;
    let Some(link) = mailer::public_link(&format!(
        "restablir-contrasenya?token={}&lang={}",
        token,
        lang.code()
    )) else {
        return answer;
    };
    let (subject, text) = reset_email(lang, &user.username, &link);
    if let Err(e) = mailer::send(&email, subject, &text).await {
        log::warn!("Could not send the reset email of user {}: {}", user.id, e);
    }
    answer
}

/// Loads the logged-in user and checks their password.
fn authenticated_user(
    conn: &mut PgConnection,
    claims: &Claims,
    password: &str,
) -> Result<User, Box<HttpResponse>> {
    let user_id: i32 = claims
        .sub
        .parse()
        .map_err(|_| Box::new(HttpResponse::BadRequest().body("Invalid user ID")))?;
    let user = users::table
        .find(user_id)
        .first::<User>(conn)
        .map_err(|_| Box::new(HttpResponse::NotFound().body("User not found")))?;
    match auth::verify_password(password, &user.password_hash) {
        Ok(true) => Ok(user),
        _ => Err(Box::new(HttpResponse::Forbidden().body("Wrong password"))),
    }
}

#[derive(Deserialize)]
pub struct ChangePasswordRequest {
    pub current_password: String,
    pub new_password: String,
}

#[put("/password")]
pub async fn change_password(
    pool: web::Data<DbPool>,
    claims: Claims,
    item: web::Json<ChangePasswordRequest>,
) -> impl Responder {
    if password_too_short(&item.new_password) {
        return HttpResponse::BadRequest().body(format!(
            "Password must have at least {} characters",
            MIN_PASSWORD_LEN
        ));
    }
    let Ok(mut conn) = pool.get() else {
        return HttpResponse::InternalServerError().body("Database connection error");
    };
    let user = match authenticated_user(&mut conn, &claims, &item.current_password) {
        Ok(u) => u,
        Err(response) => return *response,
    };
    let Ok(hashed) = auth::hash_password(&item.new_password) else {
        return HttpResponse::InternalServerError().body("Error hashing password");
    };
    // Bumping the version logs out every session; this one gets a new token
    let version = user.token_version + 1;
    if diesel::update(users::table.find(user.id))
        .set((
            users::password_hash.eq(hashed),
            users::token_version.eq(version),
        ))
        .execute(&mut conn)
        .is_err()
    {
        return HttpResponse::InternalServerError().body("Error saving password");
    }
    match auth::create_jwt(user.id, version) {
        Ok(token) => HttpResponse::Ok().json(serde_json::json!({"changed": true, "token": token})),
        Err(_) => HttpResponse::InternalServerError().body("Error creating token"),
    }
}

#[derive(Deserialize)]
pub struct DeleteAccountRequest {
    pub password: String,
}

/// Deletes the account and everything in it (integrations, devices, rules,
/// history). Devices that a rule switched on this hour are turned off first.
#[delete("/account")]
pub async fn delete_account(
    pool: web::Data<DbPool>,
    registry: web::Data<ProviderRegistry>,
    claims: Claims,
    item: web::Json<DeleteAccountRequest>,
) -> impl Responder {
    let Ok(mut conn) = pool.get() else {
        return HttpResponse::InternalServerError().body("Database connection error");
    };
    let user = match authenticated_user(&mut conn, &claims, &item.password) {
        Ok(u) => u,
        Err(response) => return *response,
    };

    let device_ids: Vec<i32> = devices::table
        .inner_join(user_integrations::table)
        .filter(user_integrations::user_id.eq(user.id))
        .select(devices::id)
        .load(&mut conn)
        .unwrap_or_default();
    drop(conn);
    super::rules::release_devices(&pool, &registry, &device_ids).await;

    let Ok(mut conn) = pool.get() else {
        return HttpResponse::InternalServerError().body("Database connection error");
    };
    // Everything else goes with ON DELETE CASCADE
    match diesel::delete(users::table.find(user.id)).execute(&mut conn) {
        Ok(_) => {
            log::info!("Deleted account {}", user.id);
            HttpResponse::Ok().json(serde_json::json!({"deleted": true}))
        }
        Err(_) => HttpResponse::InternalServerError().body("Error deleting account"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_password_minimum_length() {
        assert!(password_too_short("1234567"));
        assert!(!password_too_short("12345678"));
        // Counted in characters, not bytes
        assert!(password_too_short("àèòàèòà"));
    }

    #[test]
    fn test_auth_request_deserialization() {
        let json = r#"{"username": "testuser", "password": "testpass"}"#;
        let request: AuthRequest = serde_json::from_str(json).unwrap();

        assert_eq!(request.username, "testuser");
        assert_eq!(request.password, "testpass");
    }

    #[test]
    fn test_auth_request_with_special_characters() {
        let json = r#"{"username": "user@example.com", "password": "p@ss!w0rd#123"}"#;
        let request: AuthRequest = serde_json::from_str(json).unwrap();

        assert_eq!(request.username, "user@example.com");
        assert_eq!(request.password, "p@ss!w0rd#123");
    }

    #[test]
    fn test_auth_request_with_unicode() {
        let json = r#"{"username": "usuari_català", "password": "contraseña123"}"#;
        let request: AuthRequest = serde_json::from_str(json).unwrap();

        assert_eq!(request.username, "usuari_català");
        assert_eq!(request.password, "contraseña123");
    }

    #[test]
    fn test_auth_request_missing_field_fails() {
        let json = r#"{"username": "testuser"}"#;
        let result: Result<AuthRequest, _> = serde_json::from_str(json);

        assert!(result.is_err());
    }

    #[test]
    fn test_auth_request_empty_strings() {
        let json = r#"{"username": "", "password": ""}"#;
        let request: AuthRequest = serde_json::from_str(json).unwrap();

        assert_eq!(request.username, "");
        assert_eq!(request.password, "");
    }

    #[test]
    fn test_auth_request_long_values() {
        let long_username = "a".repeat(255);
        let long_password = "b".repeat(1000);
        let json = format!(
            r#"{{"username": "{}", "password": "{}"}}"#,
            long_username, long_password
        );
        let request: AuthRequest = serde_json::from_str(&json).unwrap();

        assert_eq!(request.username.len(), 255);
        assert_eq!(request.password.len(), 1000);
    }
}

#[cfg(test)]
mod email_tests {
    use super::valid_email;

    #[test]
    fn test_valid_email() {
        assert!(valid_email("anna@example.cat"));
        assert!(valid_email("a.b+c@sub.example.com"));
        for bad in [
            "",
            "anna",
            "anna@",
            "@example.cat",
            "anna@example",
            "an na@example.cat",
            "a@b@c.cat",
            "a@.cat",
            "a@cat.",
        ] {
            assert!(!valid_email(bad), "{bad}");
        }
    }
}
