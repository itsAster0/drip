use drip_embed::{PoolConfig, Runtime};
use std::net::SocketAddr;
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or(
        "usage: server-axum <compiled-module-path>\n  build one with: drip build parsers/ledger.drip out/ledger --export parse_csv",
    )?;
    let bytes = std::fs::read(&path)?;
    let module = drip_embed::Module::from_bytes(&bytes)?;
    let runtime = Arc::new(Runtime::with_config(module, PoolConfig::default()));

    let addr: SocketAddr = "127.0.0.1:3000".parse()?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    println!("listening on http://{addr}");
    axum::serve(listener, server_axum::app(runtime)).await?;
    Ok(())
}
