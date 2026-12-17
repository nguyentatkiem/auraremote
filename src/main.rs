use auraremote::config::AppConfig;
use auraremote::platform::create_platform;
use auraremote::server::{build_router, spawn_background_loops, AppState};
use auraremote::tls::ensure_tls_cert;
use auraremote::tunnel::{start_cloudflare_tunnel, start_named_cloudflare_tunnel};
use axum_server::tls_rustls::RustlsConfig;
use clap::Parser;
use qrcode::{render::unicode, QrCode};
use rand::Rng;
use std::net::{SocketAddr, UdpSocket};
use std::process::Command;
use std::sync::Arc;
use tracing_subscriber::EnvFilter;

#[derive(Parser, Debug)]
#[command(
    name = "auraremote",
    version,
    about = "Ultra-lightweight, AI-powered P2P remote desktop over Tailscale & LAN (MIT)"
)]
struct Cli {
    /// Port to listen on
    #[arg(short, long, default_value_t = 7443)]
    port: u16,

    /// Custom pairing PIN/token (auto-generated if omitted)
    #[arg(short, long, default_value = "")]
    token: String,

    /// Disable automatic HTTPS/TLS (fallback to plain HTTP)
    #[arg(long, default_value_t = false)]
    no_tls: bool,

    /// Expose securely over the Internet via Cloudflare Quick Tunnel (4G/5G phone access)
    #[arg(short, long, default_value_t = false)]
    internet: bool,

    /// Permanent Cloudflare Named Tunnel token (fixed custom domain, never changes on restart)
    #[arg(long, default_value = "")]
    tunnel_token: String,

    /// Public URL mapped to --tunnel-token (e.g. https://mac.yourdomain.com) for QR code generation
    #[arg(long, default_value = "")]
    public_url: String,

    /// Disable terminal QR code display
    #[arg(long, default_value_t = false)]
    no_qr: bool,
}

fn generate_pin() -> String {
    let mut rng = rand::thread_rng();
    format!("{:06}", rng.gen_range(100_000..999_999))
}

fn detect_lan_ip() -> Option<String> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    Some(sock.local_addr().ok()?.ip().to_string())
}

fn detect_tailscale_ip() -> Option<String> {
    let out = Command::new("tailscale").args(["ip", "-4"]).output().ok()?;
    if out.status.success() {
        let ip = String::from_utf8_lossy(&out.stdout)
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
        if !ip.is_empty() {
            return Some(ip);
        }
    }
    None
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env().add_directive("auraremote=info".parse()?))
        .init();

    let cli = Cli::parse();
    let token = if cli.token.is_empty() {
        generate_pin()
    } else {
        cli.token
    };

    let cfg = AppConfig::load_or_create(cli.port, token.clone());
    let platform: Arc<dyn auraremote::platform::PlatformBackend> = Arc::from(create_platform());
    let state = AppState::new(cfg.clone(), platform.clone());

    spawn_background_loops(state.clone());

    let app = build_router(state);
    let addr: SocketAddr = format!("{}:{}", cfg.bind_addr, cfg.port).parse()?;

    let lan_ip = detect_lan_ip().unwrap_or_else(|| "127.0.0.1".to_string());
    let ts_ip = detect_tailscale_ip();
    let scheme = if cli.no_tls { "http" } else { "https" };

    // Optional Internet Tunnel: permanent Named Tunnel (--tunnel-token) or 1-click Quick Tunnel (--internet)
    let _internet_tunnel = if !cli.tunnel_token.trim().is_empty() {
        println!("⏳ Đang kết nối Cloudflare Named Tunnel cố định...");
        match start_named_cloudflare_tunnel(
            cli.tunnel_token.trim(),
            if cli.public_url.trim().is_empty() {
                None
            } else {
                Some(cli.public_url.trim())
            },
        )
        .await
        {
            Ok(t) => Some(t),
            Err(e) => {
                eprintln!("⚠️ Không mở được Named Tunnel: {}", e);
                None
            }
        }
    } else if cli.internet {
        println!("⏳ Đang mở đường hầm Internet bảo mật (Cloudflare Quick Tunnel)...");
        match start_cloudflare_tunnel(cfg.port, !cli.no_tls).await {
            Ok(t) => Some(t),
            Err(e) => {
                eprintln!("⚠️ Không mở được Internet Tunnel: {}", e);
                None
            }
        }
    } else {
        None
    };

    let primary_host = ts_ip.as_deref().unwrap_or(&lan_ip);
    let connect_url = if let Some(ref t) = _internet_tunnel {
        format!("{}/?token={}", t.public_url, cfg.pairing_token)
    } else {
        format!(
            "{}://{}:{}/?token={}",
            scheme, primary_host, cfg.port, cfg.pairing_token
        )
    };

    println!("\n========================================================");
    println!(
        "  AuraRemote v{} — AI & Deep OS Remote Desktop (MIT)",
        env!("CARGO_PKG_VERSION")
    );
    println!("========================================================");
    println!("  Platform   : {}", platform.platform_name());
    println!("  Transport  : {}", if cli.no_tls { "HTTP / WS" } else { "HTTPS / WSS (Auto-TLS)" });
    println!("  Local URL  : {}://127.0.0.1:{}/?token={}", scheme, cfg.port, cfg.pairing_token);
    println!("  LAN URL    : {}://{}:{}/?token={}", scheme, lan_ip, cfg.port, cfg.pairing_token);
    if let Some(ref ts) = ts_ip {
        println!("  Tailscale  : {}://{}:{}/?token={}", scheme, ts, cfg.port, cfg.pairing_token);
    }
    if let Some(ref t) = _internet_tunnel {
        println!("  Internet   : {}/?token={}", t.public_url, cfg.pairing_token);
    } else {
        println!("  Internet   : (chạy thêm cờ --internet để điều khiển từ xa qua 4G/5G)");
    }
    println!("  Pairing PIN: {}", cfg.pairing_token);
    println!("  AI Engine  : {:?} ({})", cfg.ai.provider, cfg.ai.model);
    println!("========================================================");

    if !cli.no_qr {
        if let Ok(code) = QrCode::new(connect_url.as_bytes()) {
            let qr_str = code
                .render::<unicode::Dense1x2>()
                .dark_color(unicode::Dense1x2::Light)
                .light_color(unicode::Dense1x2::Dark)
                .build();
            println!("\nQuét mã QR bằng điện thoại để điều khiển ngay:\n{}\n", qr_str);
        }
    }

    if cli.no_tls {
        let listener = tokio::net::TcpListener::bind(addr).await?;
        axum::serve(listener, app).await?;
    } else {
        let mut hosts = vec![lan_ip];
        if let Some(ts) = ts_ip {
            hosts.push(ts);
        }
        let tls = ensure_tls_cert(&hosts)?;
        let rustls_cfg = RustlsConfig::from_pem(tls.cert_pem, tls.key_pem).await?;
        axum_server::bind_rustls(addr, rustls_cfg)
            .serve(app.into_make_service())
            .await?;
    }

    Ok(())
}
