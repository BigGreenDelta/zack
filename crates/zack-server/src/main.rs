use sqlx::PgPool;
use std::{env, net::SocketAddr, path::PathBuf, process::ExitCode, sync::Arc};
use zack_core::{Core, check_extensions, run_migrations};
use zack_proto::Id;
use zack_server::{
    ServerConfig, bind_addr, build_router_with, is_loopback, keys,
    people::{self, Found},
    sweep, vault,
};
use zack_vault::VaultRoot;

fn setting(name: &str) -> Option<String> {
    env::var(name).ok().filter(|v| !v.trim().is_empty())
}

fn root(dev: bool) -> Result<VaultRoot, String> {
    let previous = setting("ZACK_PREVIOUS_REQUEST_SECRET_KEY");
    let epoch = setting("ZACK_KEY_EPOCH");
    let Some(current) = setting("ZACK_REQUEST_SECRET_KEY") else {
        if !dev || previous.is_some() || epoch.is_some() {
            return Err("missing ZACK_REQUEST_SECRET_KEY (32 bytes, base64)".into());
        }
        tracing::warn!("development root key in use, never store real secrets here");
        return Ok(VaultRoot::new(1, *b"zack-dev-root-is-public-not-safe"));
    };
    keys::vault_root(&current, previous.as_deref(), epoch.as_deref())
}

/// A typo must not read as no workspace, or the vault check would look at nothing.
fn workspace() -> Result<Option<Id>, String> {
    setting("ZACK_WORKSPACE_ID")
        .map(|id| id.trim().parse())
        .transpose()
        .map_err(|_| "ZACK_WORKSPACE_ID must be a UUID".into())
}

fn migrations() -> PathBuf {
    if let Some(dir) = setting("MIGRATIONS_DIR") {
        return dir.into();
    }
    let local = PathBuf::from("migrations");
    if local.is_dir() {
        local
    } else {
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../migrations"))
    }
}

async fn stop() {
    use tokio::signal::{
        ctrl_c,
        unix::{SignalKind, signal},
    };
    match signal(SignalKind::terminate()) {
        Ok(mut term) => tokio::select! {
            _ = ctrl_c() => {}
            _ = term.recv() => {}
        },
        Err(_) => {
            let _ = ctrl_c().await;
        }
    }
    tracing::info!("shutting down");
}

fn port() -> Result<u16, String> {
    setting("PORT")
        .map_or(Ok(3000), |p| p.parse())
        .map_err(|_| "PORT must be a number".into())
}
/// The address people use, without a slash at the end.
fn origin(port: u16) -> String {
    setting("ZACK_PUBLIC_ORIGIN")
        .unwrap_or_else(|| format!("http://127.0.0.1:{port}"))
        .trim_end_matches('/')
        .to_owned()
}

async fn serve() -> Result<(), String> {
    let dev = setting("ZACK_DEV_MODE").is_some_and(|v| v == "1" || v == "true");
    let port = port()?;
    let named = setting("ZACK_PUBLIC_ORIGIN");
    let mut origin = origin(port);
    if !origin.starts_with("https://") && !is_loopback(&origin) {
        return Err("ZACK_PUBLIC_ORIGIN must use https outside loopback".into());
    }
    if dev && !is_loopback(&origin) {
        return Err("ZACK_DEV_MODE needs a loopback ZACK_PUBLIC_ORIGIN".into());
    }
    let address = bind_addr(
        setting("ZACK_BIND_ADDR").as_deref(),
        port,
        is_loopback(&origin),
    )?;
    let root = root(dev)?;
    let named_workspace = workspace()?;
    let url = setting("DATABASE_URL").ok_or("missing DATABASE_URL")?;
    // The runtime role should not own the schema. Without a separate URL the
    // same credentials migrate, which suits local development.
    let admin = setting("MIGRATION_DATABASE_URL").unwrap_or_else(|| url.clone());
    let pool = PgPool::connect(&admin)
        .await
        .map_err(|_| "migration database unavailable")?;
    run_migrations(&pool, &migrations())
        .await
        .map_err(|error| format!("migration failed: {error}"))?;
    let workspace = match named_workspace {
        Some(id) => Some(id),
        None => people::home(&pool)
            .await
            .map_err(|_| "the workspace could not be read")?,
    };
    vault::check_root(&pool, &root, workspace).await?;
    pool.close().await;
    let pool = zack_server::pool::runtime()
        .connect(&url)
        .await
        .map_err(|_| "database unavailable")?;
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .map_err(|error| format!("cannot bind {address}: {error}"))?;
    let address = listener.local_addr().map_err(|_| "cannot listen")?;
    // Port 0 lets the system choose, and links have to name what it chose.
    if named.is_none() {
        origin = format!("http://127.0.0.1:{}", address.port());
    }
    let vector = check_extensions(&pool)
        .await
        .map_err(|error| error.to_string())?;
    tracing::info!(?vector, dev, %origin, epoch = root.epoch(), "database ready");
    let mut core = Core::new(pool.clone(), Some(root));
    core.pgvector_enabled = vector.is_some();
    core.public_origin = origin;
    core.dev_mode = dev;
    let (stopping, mut stopped) = tokio::sync::watch::channel(false);
    let config = ServerConfig {
        // What was found can still change with an import, so the server asks again until then.
        workspace: named_workspace,
        stopping: Some(stopped.clone()),
        ..ServerConfig::from_env()
    };
    if !address.ip().is_loopback() {
        if dev {
            tracing::warn!("development mode is reachable from other machines without TLS");
        } else if !config.trust_proxy && !(config.local_only && is_loopback(&core.public_origin)) {
            tracing::warn!(
                "requests from other machines get 403 until ZACK_TRUST_PROXY=1 confirms a TLS ingress"
            );
        }
    }
    if let Some(id) = workspace {
        let link = people::start_link(&pool, &core.public_origin, id).await;
        if let Some(link) = link.map_err(|_| "the start link could not be stored")? {
            // Not through the log filter: without this line nobody gets in.
            eprintln!(
                "\n[zack] Nobody is here yet. Whoever opens this link becomes the owner. It works once, for one hour:\n[zack] {link}\n"
            );
        }
    } else {
        eprintln!(
            "\n[zack] Several workspaces have people. Set ZACK_WORKSPACE_ID to the one this server is for.\n"
        );
    }
    let core = Arc::new(core);
    let sweeper = sweep::run(
        core.clone(),
        config.workspace,
        sweep::HOURLY,
        stopped.clone(),
    );
    let app = build_router_with(core, config);
    tracing::info!(%address, "listening");
    let sweeper = tokio::spawn(sweeper);
    let server = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        stop().await;
        let _ = stopping.send(true);
    });
    // Streams end at once. A stuck request still cannot hold the process: the
    // limit stays below the ten seconds after which most hosts kill it.
    tokio::select! {
        result = async { server.await } => result.map_err(|_| "server failed")?,
        _ = async {
            let _ = stopped.wait_for(|stop| *stop).await;
            tokio::time::sleep(std::time::Duration::from_secs(8)).await;
        } => {}
    }
    // It ends with the same signal, before its connection would hold up the pool.
    let _ = sweeper.await;
    pool.close().await;
    Ok(())
}

/// `--rewrap-root`: moves stored values from the previous root key to the current one.
async fn rewrap() -> Result<u64, String> {
    let root = root(false)?;
    let workspace = workspace()?;
    let url = setting("DATABASE_URL").ok_or("missing DATABASE_URL")?;
    let pool = PgPool::connect(&url)
        .await
        .map_err(|_| "database unavailable")?;
    let workspace = match workspace {
        Some(id) => Some(id),
        // A database from before 0040 does not say. Then the check asks for the variable.
        None => match people::found(&pool).await {
            Ok(Found::One(id) | Found::Nobody(Some(id))) => Some(id),
            _ => None,
        },
    };
    let count = vault::rewrap(&pool, &root, workspace).await?;
    pool.close().await;
    Ok(count)
}

/// `--sign-in-link [ADDRESS]`: the way back in when no code can reach somebody. It needs the login of
/// the database, so only whoever runs the server can use it.
async fn sign_in_link(who: Option<&str>) -> Result<String, String> {
    let origin = origin(port()?);
    let named = workspace()?;
    let url = setting("DATABASE_URL").ok_or("missing DATABASE_URL")?;
    let pool = PgPool::connect(&url)
        .await
        .map_err(|_| "database unavailable")?;
    let workspace = match named {
        Some(id) => id,
        None => match people::found(&pool)
            .await
            .map_err(|_| "this database is not ready. Start the server once first")?
        {
            Found::One(id) | Found::Nobody(Some(id)) => id,
            Found::Nobody(None) => return Err("start the server once first".into()),
            Found::Several => {
                return Err("several workspaces have people. Set ZACK_WORKSPACE_ID".into());
            }
        },
    };
    let link = people::sign_in_link(&pool, &origin, workspace, who).await?;
    pool.close().await;
    Ok(link)
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match &args[..] {
        [] => {}
        [arg] if arg == "--rewrap-root" => {
            return match rewrap().await {
                Ok(count) => {
                    println!("rewrapped rows: {count}");
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("{error}");
                    ExitCode::FAILURE
                }
            };
        }
        [arg, who @ ..] if arg == "--sign-in-link" && who.len() < 2 => {
            let who = who.first().map(|who| who.to_string_lossy());
            return match sign_in_link(who.as_deref()).await {
                Ok(link) => {
                    eprintln!("Open this link to sign in. It works once, for one hour:");
                    println!("{link}");
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("{error}");
                    ExitCode::FAILURE
                }
            };
        }
        _ => {
            eprintln!("usage: zack-server [--rewrap-root | --sign-in-link [ADDRESS]]");
            return ExitCode::from(2);
        }
    }
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,sqlx=warn".into()),
        )
        .init();
    match serve().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "startup");
            ExitCode::FAILURE
        }
    }
}
