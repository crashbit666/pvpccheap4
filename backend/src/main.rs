use actix_cors::Cors;
use actix_web::{App, HttpResponse, HttpServer, Responder, get, web};

use backend::integrations::ProviderRegistry;
use backend::{api, db, services};

#[get("/")]
async fn health_check() -> impl Responder {
    HttpResponse::Ok().json(serde_json::json!({
        "status": "ok",
        "service": "PVPC Cheap Backend",
        "version": env!("CARGO_PKG_VERSION")
    }))
}

/// Whether the server can really work: it answers and reaches the database.
/// The container's health check asks this.
#[get("/health")]
async fn health(pool: web::Data<db::DbPool>) -> impl Responder {
    let alive = web::block(move || {
        use diesel::prelude::*;
        pool.get()
            .ok()
            .and_then(|mut conn| diesel::sql_query("SELECT 1").execute(&mut conn).ok())
            .is_some()
    })
    .await
    .unwrap_or(false);
    if alive {
        HttpResponse::Ok().body("ok")
    } else {
        HttpResponse::ServiceUnavailable().body("database unreachable")
    }
}

/// `backend healthcheck`: asks the running server for /health and exits 0 or 1.
/// The image has no curl, so the binary checks itself.
fn healthcheck() -> ! {
    use std::io::{Read, Write};
    use std::time::Duration;
    let healthy = std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], 8080)),
        Duration::from_secs(3),
    )
    .and_then(|mut stream| {
        stream.set_read_timeout(Some(Duration::from_secs(4)))?;
        stream.write_all(b"GET /health HTTP/1.0\r\nHost: localhost\r\n\r\n")?;
        let mut answer = String::new();
        stream.read_to_string(&mut answer)?;
        Ok(answer.starts_with("HTTP/1.0 200") || answer.starts_with("HTTP/1.1 200"))
    })
    .unwrap_or(false);
    std::process::exit(if healthy { 0 } else { 1 })
}

#[get("/api/providers")]
async fn list_providers(registry: web::Data<ProviderRegistry>) -> impl Responder {
    let providers: Vec<_> = registry
        .available_providers()
        .iter()
        .map(|name| {
            let provider = registry.get(name).unwrap();
            serde_json::json!({
                "name": provider.provider_name(),
                "display_name": provider.display_name(),
                "capabilities": provider.get_capabilities()
            })
        })
        .collect();

    HttpResponse::Ok().json(providers)
}

#[actix_web::main]
async fn main() -> std::io::Result<()> {
    if std::env::args().nth(1).as_deref() == Some("healthcheck") {
        healthcheck();
    }
    env_logger::init_from_env(env_logger::Env::new().default_filter_or("info"));

    // Refuse to start without a real JWT signing secret
    services::auth::ensure_jwt_secret();
    // ...nor without the key that encrypts the provider credentials
    services::credentials::ensure_credentials_key();

    // DB Pool initialization
    let database_url = std::env::var("DATABASE_URL").expect("DATABASE_URL must be set");
    let pool = db::init_pool(&database_url);
    if let Ok(mut conn) = pool.get()
        && let Err(e) = services::credentials::encrypt_legacy_rows(&mut conn)
    {
        log::error!("Could not encrypt stored credentials: {}", e);
    }

    // Provider registry. The providers that hear their devices report what
    // they say here, and the states are kept fresh apart from the requests.
    let (state_events, heard) = tokio::sync::mpsc::unbounded_channel();
    let provider_registry = ProviderRegistry::with_events(Some(state_events));
    let live_state = services::live_state::LiveState::new(pool.clone(), provider_registry.clone());
    live_state.start(heard);
    let live_state = web::Data::from(live_state);

    log::info!("Starting PVPC Cheap Backend at http://0.0.0.0:8080");
    log::info!(
        "Available providers: {:?}",
        provider_registry.available_providers()
    );

    // Shared by the workers: the daily allowance of rules written in plain words
    let draft_limit = web::Data::new(services::rule_assistant::DailyLimit::default());

    HttpServer::new(move || {
        App::new()
            .wrap(Cors::permissive())
            .app_data(web::Data::new(pool.clone()))
            .app_data(web::Data::new(provider_registry.clone()))
            .app_data(live_state.clone())
            .app_data(draft_limit.clone())
            .service(health_check)
            .service(health)
            .service(list_providers)
            .configure(api::config)
    })
    .bind(("0.0.0.0", 8080))?
    .run()
    .await
}
