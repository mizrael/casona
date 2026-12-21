use std::io::BufRead;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use casona::address::{Acme, Address, DuckDns, LETS_ENCRYPT, Parts};
use casona::app::AppState;
use casona::auth::{self, Role};
use casona::automations::{Automations, engine};
use casona::cameras::Cameras;
use casona::contract::LogLevel;
use casona::entries::{self, Entries, MasterKey};
use casona::found::Found;
use casona::logs::{CORE, CORE_VERSION, Log, Logs};
use casona::notifications::{self, Notifications};
use casona::plugins::Plugins;
use casona::state::Hub;
use casona::{api, db, history, mqtt, tls};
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
        #[arg(long, env = "CASONA_WEB")]
        web: Option<PathBuf>,
        #[command(flatten)]
        address: AddressArgs,
        #[command(flatten)]
        mqtt: Box<MqttArgs>,
    },
    SetupCode,
    Health {
        #[arg(long, default_value_t = 8443)]
        port: u16,
    },
    Backup {
        file: PathBuf,
    },
    Rollback {
        snapshot: PathBuf,
    },
    User {
        #[command(subcommand)]
        command: UserCommand,
    },
}

#[derive(clap::Args)]
struct AddressArgs {
    #[arg(long, env = "CASONA_ACME_DIRECTORY", default_value = LETS_ENCRYPT)]
    acme_directory: String,
    #[arg(long, env = "CASONA_HOST_IP")]
    host_ip: Option<String>,
}

#[derive(clap::Args)]
struct MqttArgs {
    #[arg(long, env = "CASONA_MQTT_HOST")]
    mqtt_host: Option<String>,
    #[arg(long, env = "CASONA_MQTT_PORT", default_value_t = 1883)]
    mqtt_port: u16,
    #[arg(long, env = "CASONA_MQTT_USER", default_value = "core")]
    mqtt_user: String,
    #[arg(
        long,
        env = "CASONA_MQTT_PASSWORD_FILE",
        default_value = "/run/secrets/mqtt_core_password"
    )]
    mqtt_password_file: PathBuf,
    #[arg(long, env = "CASONA_MASTER_KEY_FILE", default_value = "/run/secrets/master_key")]
    master_key_file: PathBuf,
    #[arg(long, env = "CASONA_INSTALLER_SOCKET", default_value = "/run/installer/sock")]
    installer_socket: PathBuf,
    #[arg(long, env = "CASONA_GO2RTC")]
    go2rtc: Option<String>,
    #[arg(
        long,
        env = "CASONA_GO2RTC_PASSWORD_FILE",
        default_value = "/run/secrets/go2rtc_password"
    )]
    go2rtc_password_file: PathBuf,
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
    if let Some(Command::SetupCode) = &cli.command {
        let code = std::fs::read_to_string(cli.data.join("setup/code"))?;
        println!("{code}");
        return Ok(());
    }
    if let Some(Command::Health { port }) = &cli.command {
        std::net::TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], *port)), Duration::from_secs(3))?;
        return Ok(());
    }
    if let Some(Command::Rollback { snapshot }) = &cli.command {
        db::rollback(&cli.data.join("casona.db"), snapshot).await?;
        println!("restored {}; start core again", snapshot.display());
        return Ok(());
    }
    let pool = db::open(&cli.data.join("casona.db")).await?;
    let command = match cli.command {
        Some(command) => command,
        None => Cli::parse_from(["casona", "serve"])
            .command
            .ok_or_else(|| anyhow::anyhow!("no command"))?,
    };
    match command {
        Command::Serve {
            listen,
            history_days,
            web,
            address,
            mqtt,
        } => serve(cli.data, pool, listen, history_days, web, address, *mqtt).await,
        Command::SetupCode | Command::Health { .. } | Command::Rollback { .. } => Ok(()),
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

async fn serve(
    data: PathBuf,
    pool: sqlx::SqlitePool,
    listen: SocketAddr,
    history_days: u32,
    web: Option<PathBuf>,
    address: AddressArgs,
    mqtt: MqttArgs,
) -> anyhow::Result<()> {
    let (writer, history_task) = history::spawn_writer(pool.clone());
    history::spawn_retention(pool.clone(), history_days);
    let tls = tls::load(&data.join("tls"))?;
    let automations = Automations::load(pool.clone()).await?;
    let logs = Logs::spawn(pool.clone());
    notifications::reset_core(&pool).await?;
    logs.write(Log::new(
        CORE,
        LogLevel::Info,
        format!("Core started · v{CORE_VERSION}"),
    ));
    let (dispatcher, dispatcher_rx) = engine::channel();
    let address = secure_address(&data, &pool, &tls, &logs, &mqtt.master_key_file, address)
        .await
        .unwrap_or_else(|e| {
            tracing::warn!(error = %e, "secure address disabled");
            None
        });
    let state = match mqtt.mqtt_host {
        None => {
            tracing::warn!("CASONA_MQTT_HOST not set; plugins disabled");
            AppState::new(
                pool.clone(),
                Hub::spawn_with(vec![dispatcher, writer], vec![logs.devices()]),
                automations,
                logs,
            )
        }
        Some(host) => {
            let key = MasterKey::load(&mqtt.master_key_file)?;
            let password = std::fs::read_to_string(&mqtt.mqtt_password_file)
                .map_err(|e| anyhow::anyhow!("reading {}: {e}", mqtt.mqtt_password_file.display()))?
                .trim()
                .to_owned();
            let entries = Entries::new(pool.clone(), key);
            entries::spawn_purge(entries.clone());
            let (out, out_rx) = tokio::sync::mpsc::channel(1024);
            let (inputs_tx, inputs_rx) = tokio::sync::mpsc::channel(1024);
            let config = mqtt::Config {
                host,
                port: mqtt.mqtt_port,
                user: mqtt.mqtt_user,
                password,
            };
            let (found_tx, found_rx) = tokio::sync::mpsc::channel(256);
            let (notify_tx, notify_rx) = tokio::sync::mpsc::channel(64);
            let (events, events_rx) = tokio::sync::mpsc::channel(1024);
            let hub = Hub::spawn_with(vec![dispatcher, writer], vec![events, logs.devices()]);
            mqtt::spawn(
                config,
                inputs_tx.clone(),
                found_tx,
                notify_tx,
                out_rx,
                events_rx,
                hub.metrics.clone(),
            );
            let cameras = match mqtt.go2rtc {
                Some(base) => {
                    let password = std::fs::read_to_string(&mqtt.go2rtc_password_file)
                        .map_err(|e| anyhow::anyhow!("reading {}: {e}", mqtt.go2rtc_password_file.display()))?;
                    Some(Cameras::spawn(base, password.trim(), hub.clone()))
                }
                None => None,
            };
            let plugins = Plugins::spawn(
                hub.clone(),
                entries.clone(),
                out,
                inputs_tx,
                inputs_rx,
                cameras.clone(),
                logs.clone(),
            )
            .await?;
            let found = Found::spawn(pool.clone(), hub.clone(), plugins.clone(), found_rx);
            let notifications = Notifications::spawn(pool.clone(), logs.clone(), Some(plugins.clone()), notify_rx);
            AppState::new(pool.clone(), hub, automations, logs)
                .with_notifications(notifications)
                .with_installer(casona::installer::Installer::new(mqtt.installer_socket.clone()))
                .with_plugins(plugins, entries)
                .with_found(found)
                .with_cameras(cameras)
        }
    };
    let mut state = state.with_data(data.clone()).with_address(address);
    match casona::metric_history::MetricStore::open(&data).await {
        Ok(store) => state.metric_store = Some(store),
        Err(error) => tracing::error!(%error, "metrics history unavailable"),
    }
    state.hub.metrics.start(state.metric_store.clone());
    state.assistant.start(&pool, state.logs.clone()).await?;
    if !auth::has_users(&pool).await.map_err(|e| anyhow::anyhow!("{e}"))? {
        std::fs::create_dir_all(data.join("setup"))?;
        state.setup_code.generate(data.join("setup/code"))?;
        tracing::warn!("no users yet; run casona setup-code to finish setup");
    }
    api::devices::load_labels(&pool, &state.hub).await?;
    if let Some(installer) = state.installer.clone() {
        state.updates = casona::update::Updates::new(
            pool.clone(),
            installer.clone(),
            state.notifications.clone(),
            state.logs.clone(),
            &data,
        )
        .map(std::sync::Arc::new);
        if let Some(updates) = state.updates.clone() {
            updates.spawn();
        }
        casona::api::installs::spawn_notices(installer.clone(), state.notifications.clone());
        casona::installer::spawn_watch(installer, state.logs.clone());
        casona::api::installs::spawn_reconcile(state.clone());
    }
    let plugins = state.plugins.as_ref().map(|(p, _)| p.clone());
    engine::spawn(
        dispatcher_rx,
        state.automations.subscribe(),
        state.hub.clone(),
        plugins.clone(),
    );
    let router = api::router(state, tls.user_supplied, web.as_deref());

    let handle = axum_server::Handle::new();
    tokio::spawn(shutdown(handle.clone()));
    tracing::info!(%listen, "listening");
    axum_server::bind_rustls(listen, tls.config)
        .handle(handle)
        .serve(router.into_make_service_with_connect_info::<SocketAddr>())
        .await?;
    if let Some(plugins) = plugins {
        plugins.shutdown().await;
    }
    if tokio::time::timeout(Duration::from_secs(10), history_task)
        .await
        .is_err()
    {
        tracing::warn!("history writer did not drain in time");
    }
    Ok(())
}

async fn secure_address(
    data: &std::path::Path,
    pool: &sqlx::SqlitePool,
    tls: &tls::Tls,
    logs: &Logs,
    key_file: &std::path::Path,
    args: AddressArgs,
) -> anyhow::Result<Option<Address>> {
    if !key_file.exists() {
        tracing::warn!("no master key; secure address disabled");
        return Ok(None);
    }
    let host_ip = args.host_ip.as_deref().filter(|ip| !ip.is_empty()).and_then(|ip| {
        let hint = casona::address::host_hint(ip);
        if hint.is_none() {
            tracing::warn!(ip, "CASONA_HOST_IP is not a LAN address; ignored");
        }
        hint
    });
    let address = Address::spawn(Parts {
        pool: pool.clone(),
        key: MasterKey::load(key_file)?,
        certs: tls.certs.clone(),
        logs: logs.clone(),
        records: Box::new(DuckDns::new()?),
        issuer: Box::new(Acme {
            directory: args.acme_directory,
            dir: data.join("tls"),
            root: None,
            propagation: Duration::from_secs(60),
        }),
        dir: data.join("tls"),
        host_ip,
    })
    .await?;
    Ok(Some(address))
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
