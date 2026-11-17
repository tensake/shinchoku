use shinchoku::{Config, initialize, serve};
use sqlx::postgres::PgPoolOptions;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let address = std::env::var("BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:1040".into());
    let listener = tokio::net::TcpListener::bind(&address).await?;
    let port = listener.local_addr()?.port();
    let db = PgPoolOptions::new()
        .max_connections(16)
        .connect(&std::env::var("DATABASE_URL")?)
        .await?;
    let config = Config {
        public_origin: std::env::var("PUBLIC_ORIGIN")
            .unwrap_or_else(|_| format!("http://localhost:{port}")),
        recovery_password: std::env::var("UNSECURE_ADMIN_RECOVERY_PASSWORD")
            .ok()
            .filter(|value| !value.is_empty()),
        trusted_proxy: std::env::var("TRUSTED_PROXY_IP")
            .ok()
            .map(|ip| ip.parse())
            .transpose()?,
    };
    if !config.public_origin.starts_with("https://") && !listener.local_addr()?.ip().is_loopback() {
        return Err("An HTTP listener must bind to a loopback address".into());
    }
    let app = initialize(db, config).await?;
    tracing::info!(address = %listener.local_addr()?, "Shinchoku is listening");
    serve(listener, app).await?;
    Ok(())
}
