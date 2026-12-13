//! An xfr server for the device tests in CI (docs/testing.md):
//! `cargo run -p hoplens-bandwidth --example xfr_server -- 5201 [psk]`.
//! IPv4, TCP and QUIC on the same port, until killed.

fn main() {
    let mut args = std::env::args().skip(1);
    let port = args.next().and_then(|p| p.parse().ok()).unwrap_or(5201u16);
    let psk = args.next();
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    rt.block_on(async move {
        let config = xfr::ServerConfig {
            port,
            one_off: false,
            enable_quic: true,
            no_mdns: true,
            auth: xfr::auth::AuthConfig { psk },
            address_family: xfr::net::AddressFamily::V4Only,
            ..Default::default()
        };
        if let Err(e) = xfr::Server::new(config).run().await {
            eprintln!("xfr server: {e}");
            std::process::exit(1);
        }
    });
}
