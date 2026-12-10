use std::io::BufRead;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use casona::app::AppState;
use casona::auth::{self, Role};
use casona::state::Hub;
use casona::{api, db, history, tls};
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(version, about = "Casona home automation hub")]
struct Cli {
    #[arg(long, env = "CASONA_DATA", default_value = "/data", global = true)]
    data: PathBuf,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    Serve {
        #[arg(long, env = "CASONA_LISTEN", default_value = "0.0.0.0:8443")]
        listen: SocketAddr,
        #[arg(long, env = "CASONA_HISTORY_DAYS", default_value_t = 10)]
        history_days: u32,
    },
    Backup {
        file: PathBuf,
    },
    User {
        #[command(subcommand)]
        command: UserCommand,
    },
}

#[derive(Subcommand)]
enum UserCommand {
    Add {
        name: String,
        #[arg(long)]
        admin: bool,
    },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    let cli = Cli::parse();
    let pool = db::open(&cli.data.join("casona.db")).await?;
    match cli.command.unwrap_or(Command::Serve {
        listen: SocketAddr::from(([0, 0, 0, 0], 8443)),
        history_days: 10,
    }) {
        Command::Serve { listen, history_days } => serve(cli.data, pool, listen, history_days).await,
        Command::Backup { file } => {
            db::backup(&pool, &file).await?;
            println!("backup written to {}", file.display());
            Ok(())
        }
        Command::User {
            command: UserCommand::Add { name, admin },
        } => {
            eprintln!("password:");
            let mut password = String::new();
            std::io::stdin().lock().read_line(&mut password)?;
            let password = password.trim_end_matches(['\r', '\n']).to_owned();
            let role = if admin { Role::Admin } else { Role::User };
            let user = auth::create_user(&pool, &name, password, role)
                .await
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            println!("created user {} ({:?})", user.name, user.role);
            Ok(())
        }
    }
}

async fn serve(data: PathBuf, pool: sqlx::SqlitePool, listen: SocketAddr, history_days: u32) -> anyhow::Result<()> {
    let (writer, history_task) = history::spawn_writer(pool.clone());
    history::spawn_retention(pool.clone(), history_days);
    let hub = Hub::spawn(vec![writer]);
    let tls = tls::load(&data.join("tls")).await?;
    let router = api::router(AppState::new(pool, hub), tls.user_supplied);

    let handle = axum_server::Handle::new();
    tokio::spawn(shutdown(handle.clone()));
    tracing::info!(%listen, "listening");
    axum_server::bind_rustls(listen, tls.config)
        .handle(handle)
        .serve(router.into_make_service_with_connect_info::<SocketAddr>())
        .await?;
    if tokio::time::timeout(Duration::from_secs(10), history_task)
        .await
        .is_err()
    {
        tracing::warn!("history writer did not drain in time");
    }
    Ok(())
}

async fn shutdown(handle: axum_server::Handle<SocketAddr>) {
    let ctrl_c = tokio::signal::ctrl_c();
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {}
        _ = term => {}
    }
    handle.graceful_shutdown(Some(Duration::from_secs(10)));
}
