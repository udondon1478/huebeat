use std::net::SocketAddr;

use hue_client::pin::probe;

#[tokio::main]
async fn main() -> std::process::ExitCode {
    let mut args = std::env::args().skip(1);
    let endpoint = args
        .next()
        .and_then(|ip| ip.parse::<std::net::IpAddr>().ok());
    match (endpoint, args.next()) {
        (Some(ip), None) => match probe(SocketAddr::new(ip, 443)).await {
            Ok(fingerprint) => {
                println!("Observed bridge TLS SHA-256 fingerprint: {fingerprint}");
                std::process::ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("Bridge probe failed: {error}");
                std::process::ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!("usage: diag <bridge-ip>");
            std::process::ExitCode::FAILURE
        }
    }
}
