use anyhow::{anyhow, Result};
use regex::Regex;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::time::{timeout, Duration};

pub struct InternetTunnel {
    pub public_url: String,
    _child: Child,
}

/// Starts a zero-config HTTPS Internet tunnel via `cloudflared` (Cloudflare Quick Tunnel)
/// so phones on 4G/5G anywhere on the Internet can connect securely without router port-forwarding.
pub async fn start_cloudflare_tunnel(local_port: u16, use_tls: bool) -> Result<InternetTunnel> {
    let local_url = if use_tls {
        format!("https://127.0.0.1:{}", local_port)
    } else {
        format!("http://127.0.0.1:{}", local_port)
    };

    let mut cmd = Command::new("cloudflared");
    cmd.args(["tunnel", "--url", &local_url, "--no-autoupdate"]);
    if use_tls {
        cmd.arg("--no-tls-verify");
    }
    cmd.stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = cmd.spawn().map_err(|e| {
        anyhow!(
            "Không tìm thấy `cloudflared` ({}). Cài nhanh bằng: brew install cloudflared",
            e
        )
    })?;

    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| anyhow!("Failed to capture cloudflared stderr"))?;

    let url_re = Regex::new(r"https://[a-zA-Z0-9\-]+\.trycloudflare\.com").unwrap();
    let mut lines = BufReader::new(stderr).lines();

    let public_url = timeout(Duration::from_secs(20), async {
        while let Ok(Some(line)) = lines.next_line().await {
            if let Some(m) = url_re.find(&line) {
                return Ok(m.as_str().to_string());
            }
        }
        Err(anyhow!("cloudflared exited before publishing a public URL"))
    })
    .await
    .map_err(|_| anyhow!("Timed out waiting for Cloudflare Quick Tunnel URL"))??;

    tokio::spawn(async move {
        while let Ok(Some(_)) = lines.next_line().await {}
    });

    Ok(InternetTunnel {
        public_url,
        _child: child,
    })
}

/// Starts a permanent, fixed-domain Cloudflare Named Tunnel using a user-provided tunnel token
/// (`cloudflared tunnel run --token <TOKEN>`). URL never changes across restarts!
pub async fn start_named_cloudflare_tunnel(
    token: &str,
    public_url: Option<&str>,
) -> Result<InternetTunnel> {
    let mut cmd = Command::new("cloudflared");
    cmd.args(["tunnel", "--no-autoupdate", "run", "--token", token]);
    cmd.stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);

    let child = cmd.spawn().map_err(|e| {
        anyhow!(
            "Không khởi chạy được Named Cloudflare Tunnel ({}). Kiểm tra `cloudflared`.",
            e
        )
    })?;

    let url = public_url
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.trim_end_matches('/').to_string())
        .unwrap_or_else(|| "https://<your-cloudflare-tunnel-domain>".to_string());

    Ok(InternetTunnel {
        public_url: url,
        _child: child,
    })
}
