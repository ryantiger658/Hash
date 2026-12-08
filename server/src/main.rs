#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // `hash-server healthcheck` is used by the Docker HEALTHCHECK.
    if std::env::args().nth(1).as_deref() == Some("healthcheck") {
        std::process::exit(hash_server::healthcheck());
    }
    hash_server::run().await
}
