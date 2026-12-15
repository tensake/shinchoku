use std::{io, process::ExitCode};

use shinchoku::{Config, initialize, serve};
use sqlx::postgres::PgPoolOptions;

fn main() -> ExitCode {
    // Otherwise glibc raises its mmap threshold after the first Argon2 hash,
    // leaving subsequent 19 MiB buffers resident in thread-local arenas.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: set the allocator policy before starting any runtime threads.
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, 128 * 1024);
    }

    match load_local_env().and_then(|()| run()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Shinchoku startup failed. {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    // Avoid a separate set of allocator and runtime caches per logical CPU.
    let mut runtime = tokio::runtime::Builder::new_multi_thread();
    if std::env::var_os("TOKIO_WORKER_THREADS").is_none() {
        runtime.worker_threads(2);
    }
    runtime.enable_all().build()?.block_on(start())
}

async fn start() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let database_url = match std::env::var("DATABASE_URL") {
        Ok(url) if !url.trim().is_empty() => url,
        Ok(_) | Err(std::env::VarError::NotPresent) => {
            return Err("Set DATABASE_URL to a PostgreSQL connection string in your environment or in .env. See README.md for local setup.".into());
        }
        Err(std::env::VarError::NotUnicode(_)) => {
            return Err("DATABASE_URL must be valid UTF-8.".into());
        }
    };

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let address = std::env::var("BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:1040".into());
    let listener = tokio::net::TcpListener::bind(&address)
        .await
        .map_err(|error| format!("Could not listen on {address}. {error}"))?;
    let port = listener.local_addr()?.port();
    let db = PgPoolOptions::new()
        .max_connections(16)
        .connect(&database_url)
        .await
        .map_err(|error| format!("Could not connect to PostgreSQL. {error}"))?;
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

fn load_local_env() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    match dotenvy::from_path(".env") {
        Ok(()) => Ok(()),
        Err(dotenvy::Error::Io(error)) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(dotenvy::Error::LineParse(_, column)) => Err(format!(
            "Could not parse .env near column {column}. Check the KEY=value entries."
        )
        .into()),
        Err(error) => Err(format!("Could not read .env. {error}").into()),
    }
}
