use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Serialize)]
pub struct ShellResult {
    pub command: String,
    pub cwd: String,
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProcessInfo {
    pub pid: u32,
    pub cpu: String,
    pub mem: String,
    pub command: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemStats {
    pub hostname: String,
    pub os: String,
    pub cpu_load: String,
    pub memory_summary: String,
    pub battery: String,
    pub volume: u8,
    pub launch_agent_installed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunningApp {
    pub name: String,
    pub active: bool,
}

pub fn home_dir() -> PathBuf {
    std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
}

/// Checks if a shell command is potentially destructive/sensitive for Human-in-the-loop Safety Guard.
pub fn is_dangerous_shell_cmd(cmd: &str) -> Option<&'static str> {
    let lower = cmd.to_lowercase();
    let rules = [
        ("rm -rf", "Lệnh xóa đệ quy nguy hiểm (rm -rf)"),
        ("rm -r ", "Lệnh xóa thư mục (rm -r)"),
        ("sudo ", "Lệnh yêu cầu quyền quản trị (sudo)"),
        ("mkfs", "Lệnh định dạng ổ đĩa (mkfs)"),
        ("dd if=", "Lệnh ghi trực tiếp thiết bị khối (dd)"),
        ("shutdown", "Lệnh tắt máy (shutdown)"),
        ("reboot", "Lệnh khởi động lại máy (reboot)"),
        ("chmod 777", "Thay đổi quyền không an toàn (chmod 777)"),
        ("kill -9", "Buộc dừng tiến trình đột ngột (kill -9)"),
        ("killall", "Dừng hàng loạt tiến trình (killall)"),
        (":(){", "Fork bomb"),
    ];
    for (kw, reason) in rules {
        if lower.contains(kw) {
            return Some(reason);
        }
    }
    None
}

/// Executes a shell command in the host's native shell.
pub fn run_shell_command(cmd: &str, cwd: Option<&str>) -> Result<ShellResult> {
    let work_dir = cwd
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(home_dir);

    #[cfg(target_os = "windows")]
    let output = Command::new("powershell")
        .args(["-NoProfile", "-Command", cmd])
        .current_dir(&work_dir)
        .output()?;

    #[cfg(not(target_os = "windows"))]
    let output = Command::new("/bin/zsh")
        .args(["-lc", cmd])
        .current_dir(&work_dir)
        .output()
        .or_else(|_| {
            Command::new("/bin/sh")
                .args(["-c", cmd])
                .current_dir(&work_dir)
                .output()
        })?;

    Ok(ShellResult {
        command: cmd.to_string(),
        cwd: work_dir.to_string_lossy().to_string(),
        exit_code: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).to_string(),
        stderr: String::from_utf8_lossy(&output.stderr).to_string(),
    })
}

/// Lists directory contents sorted with folders first.
pub fn list_directory(path: Option<&str>) -> Result<(String, Vec<FileEntry>)> {
    let target = match path {
        Some(p) if !p.trim().is_empty() => {
            if p == "~" {
                home_dir()
            } else if let Some(rest) = p.strip_prefix("~/") {
                home_dir().join(rest)
            } else {
                PathBuf::from(p)
            }
        }
        _ => home_dir(),
    };

    let mut entries = Vec::new();
    for entry in std::fs::read_dir(&target)? {
        if let Ok(e) = entry {
            let meta = e.metadata().ok();
            let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
            let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
            let p = e.path();
            entries.push(FileEntry {
                name: e.file_name().to_string_lossy().to_string(),
                path: p.to_string_lossy().to_string(),
                is_dir,
                size,
            });
        }
    }

    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    Ok((target.to_string_lossy().to_string(), entries))
}

pub fn write_uploaded_file(dir: &str, filename: &str, bytes: &[u8]) -> Result<String> {
    let clean_name = Path::new(filename)
        .file_name()
        .ok_or_else(|| anyhow!("Invalid filename"))?;
    let base = if dir.trim().is_empty() || dir == "~" {
        home_dir()
    } else {
        PathBuf::from(dir)
    };
    let dest = base.join(clean_name);
    std::fs::write(&dest, bytes)?;
    Ok(dest.to_string_lossy().to_string())
}

pub fn read_download_file(path: &str) -> Result<(String, Vec<u8>)> {
    let p = PathBuf::from(path);
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "download.bin".to_string());
    let data = std::fs::read(&p)?;
    Ok((name, data))
}

/// Bidirectional Host Clipboard
pub fn get_clipboard() -> Result<String> {
    #[cfg(target_os = "macos")]
    {
        let out = Command::new("pbpaste").output()?;
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    }
    #[cfg(target_os = "linux")]
    {
        let out = Command::new("wl-paste")
            .output()
            .or_else(|_| Command::new("xclip").args(["-o", "-selection", "clipboard"]).output())?;
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    }
    #[cfg(target_os = "windows")]
    {
        let out = Command::new("powershell")
            .args(["-NoProfile", "-Command", "Get-Clipboard"])
            .output()?;
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    }
}

pub fn set_clipboard(text: &str) -> Result<()> {
    use std::io::Write;
    #[cfg(target_os = "macos")]
    {
        let mut child = Command::new("pbcopy")
            .stdin(std::process::Stdio::piped())
            .spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(text.as_bytes())?;
        }
        let _ = child.wait();
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        let mut child = Command::new("wl-copy")
            .stdin(std::process::Stdio::piped())
            .spawn()
            .or_else(|_| {
                Command::new("xclip")
                    .args(["-selection", "clipboard"])
                    .stdin(std::process::Stdio::piped())
                    .spawn()
            })?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(text.as_bytes())?;
        }
        let _ = child.wait();
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        let escaped = text.replace('\'', "''");
        let _ = Command::new("powershell")
            .args(["-NoProfile", "-Command", &format!("Set-Clipboard -Value '{}'", escaped)])
            .status()?;
        Ok(())
    }
}

/// System telemetry: CPU load, memory, battery, volume, LaunchAgent status
pub fn get_system_stats() -> SystemStats {
    let hostname = Command::new("hostname")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|_| "AuraHost".into());

    let cpu_load = Command::new("uptime")
        .output()
        .map(|o| {
            let s = String::from_utf8_lossy(&o.stdout);
            s.split("load averages:")
                .nth(1)
                .or_else(|| s.split("load average:").nth(1))
                .map(|x| x.trim().to_string())
                .unwrap_or_else(|| "N/A".into())
        })
        .unwrap_or_else(|_| "N/A".into());

    let memory_summary = get_memory_summary();
    let battery = get_battery_summary();
    let volume = get_volume();
    let launch_agent_installed = launch_agent_path().exists();

    SystemStats {
        hostname,
        os: format!("{} ({})", std::env::consts::OS, std::env::consts::ARCH),
        cpu_load,
        memory_summary,
        battery,
        volume,
        launch_agent_installed,
    }
}

fn get_memory_summary() -> String {
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = Command::new("sysctl").args(["-n", "hw.memsize"]).output() {
            if let Ok(bytes) = String::from_utf8_lossy(&out.stdout).trim().parse::<u64>() {
                let gb = bytes as f64 / 1024.0 / 1024.0 / 1024.0;
                return format!("{:.0} GB Unified", gb);
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(meminfo) = std::fs::read_to_string("/proc/meminfo") {
            let mut total_kb = 0u64;
            let mut avail_kb = 0u64;
            for line in meminfo.lines() {
                if line.starts_with("MemTotal:") {
                    total_kb = line.split_whitespace().nth(1).and_then(|v| v.parse().ok()).unwrap_or(0);
                } else if line.starts_with("MemAvailable:") {
                    avail_kb = line.split_whitespace().nth(1).and_then(|v| v.parse().ok()).unwrap_or(0);
                }
            }
            if total_kb > 0 {
                let used_gb = (total_kb.saturating_sub(avail_kb)) as f64 / 1024.0 / 1024.0;
                let total_gb = total_kb as f64 / 1024.0 / 1024.0;
                return format!("{:.1} / {:.1} GB", used_gb, total_gb);
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(out) = Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                "$o=Get-CimInstance Win32_OperatingSystem; '{0:N1} / {1:N1} GB' -f (($o.TotalVisibleMemorySize-$o.FreePhysicalMemory)/1MB),($o.TotalVisibleMemorySize/1MB)",
            ])
            .output()
        {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                return s;
            }
        }
    }
    "Available".into()
}

fn get_battery_summary() -> String {
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = Command::new("pmset").args(["-g", "batt"]).output() {
            let s = String::from_utf8_lossy(&out.stdout);
            for line in s.lines() {
                if line.contains('%') {
                    if let Some(pct) = line.split('\t').nth(1) {
                        return pct.split(';').take(2).collect::<Vec<_>>().join(" • ");
                    }
                }
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        for bat in ["BAT0", "BAT1"] {
            let cap_path = format!("/sys/class/power_supply/{}/capacity", bat);
            let st_path = format!("/sys/class/power_supply/{}/status", bat);
            if let Ok(cap) = std::fs::read_to_string(&cap_path) {
                let st = std::fs::read_to_string(&st_path).unwrap_or_else(|_| "Battery".into());
                return format!("{}% • {}", cap.trim(), st.trim());
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(out) = Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                "$b=Get-CimInstance Win32_Battery | Select-Object -First 1; if($b){ \"$($b.EstimatedChargeRemaining)%\" } else { 'AC Power' }",
            ])
            .output()
        {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                return s;
            }
        }
    }
    "AC Power".into()
}

pub fn get_volume() -> u8 {
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = Command::new("osascript")
            .args(["-e", "output volume of (get volume settings)"])
            .output()
        {
            if let Ok(v) = String::from_utf8_lossy(&out.stdout).trim().parse::<u8>() {
                return v.min(100);
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(out) = Command::new("pactl")
            .args(["get-sink-volume", "@DEFAULT_SINK@"])
            .output()
        {
            let s = String::from_utf8_lossy(&out.stdout);
            for tok in s.split_whitespace() {
                if let Some(pct) = tok.strip_suffix('%') {
                    if let Ok(v) = pct.parse::<u8>() {
                        return v.min(100);
                    }
                }
            }
        }
    }
    50
}

pub fn set_volume(level: u8) -> Result<()> {
    let clamped = level.min(100);
    #[cfg(target_os = "macos")]
    {
        Command::new("osascript")
            .args(["-e", &format!("set volume output volume {}", clamped)])
            .status()?;
    }
    #[cfg(target_os = "linux")]
    {
        let pct = format!("{}%", clamped);
        let ok = Command::new("pactl")
            .args(["set-sink-volume", "@DEFAULT_SINK@", &pct])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !ok {
            let _ = Command::new("amixer")
                .args(["sset", "Master", &pct])
                .status();
        }
    }
    #[cfg(target_os = "windows")]
    {
        let _ = clamped;
    }
    Ok(())
}

pub fn power_action(action: &str) -> Result<String> {
    #[cfg(target_os = "macos")]
    match action {
        "lock" => {
            let _ = Command::new("osascript")
                .args([
                    "-e",
                    r#"tell application "System Events" to keystroke "q" using {control down, command down}"#,
                ])
                .status();
            Ok("Đã gửi lệnh khóa màn hình".into())
        }
        "sleep_display" => {
            Command::new("pmset").arg("displaysleepnow").status()?;
            Ok("Đã tắt màn hình (Display Sleep)".into())
        }
        "wake" => {
            Command::new("caffeinate").args(["-u", "-t", "2"]).status()?;
            Ok("Đã đánh thức màn hình".into())
        }
        _ => Err(anyhow!("Unsupported power action: {}", action)),
    }
    #[cfg(target_os = "linux")]
    match action {
        "lock" => {
            let _ = Command::new("loginctl").arg("lock-session").status();
            Ok("Đã gửi lệnh khóa màn hình (loginctl)".into())
        }
        "sleep_display" => {
            let _ = Command::new("xset").args(["dpms", "force", "off"]).status();
            Ok("Đã tắt màn hình (DPMS off)".into())
        }
        "wake" => {
            let _ = Command::new("xset").args(["dpms", "force", "on"]).status();
            Ok("Đã đánh thức màn hình".into())
        }
        _ => Err(anyhow!("Unsupported power action: {}", action)),
    }
    #[cfg(target_os = "windows")]
    match action {
        "lock" => {
            Command::new("rundll32.exe")
                .args(["user32.dll,LockWorkStation"])
                .status()?;
            Ok("Đã khóa máy Windows".into())
        }
        "sleep_display" => {
            let _ = Command::new("powershell")
                .args(["-NoProfile", "-Command", "(Add-Type '[DllImport(\"user32.dll\")]public static extern int SendMessage(int hWnd,int hMsg,int wParam,int lParam);' -Name a -PassThru)::SendMessage(-1,0x0112,0xF170,2)"])
                .status();
            Ok("Đã tắt màn hình Windows".into())
        }
        "wake" => Ok("Đã gửi tín hiệu đánh thức".into()),
        _ => Err(anyhow!("Unsupported power action: {}", action)),
    }
}

pub fn list_top_processes() -> Vec<ProcessInfo> {
    let mut list = Vec::new();
    #[cfg(target_os = "windows")]
    {
        if let Ok(out) = Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                "Get-Process | Sort-Object CPU -Descending | Select-Object -First 15 | ForEach-Object { \"$($_.Id)|$([math]::Round($_.CPU,1))s|$([math]::Round($_.WorkingSet64/1MB,0))MB|$($_.ProcessName)\" }",
            ])
            .output()
        {
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                let p: Vec<&str> = line.split('|').collect();
                if p.len() >= 4 {
                    if let Ok(pid) = p[0].parse::<u32>() {
                        list.push(ProcessInfo {
                            pid,
                            cpu: p[1].into(),
                            mem: p[2].into(),
                            command: p[3].into(),
                        });
                    }
                }
            }
        }
        return list;
    }

    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(out) = Command::new("ps")
            .args(["-Ao", "pid,pcpu,pmem,comm", "-r"])
            .output()
            .or_else(|_| Command::new("ps").args(["-eo", "pid,pcpu,pmem,comm", "--sort=-pcpu"]).output())
        {
            let txt = String::from_utf8_lossy(&out.stdout);
            for line in txt.lines().skip(1).take(18) {
                let parts: Vec<&str> = line.split_whitespace().collect();
                if parts.len() >= 4 {
                    if let Ok(pid) = parts[0].parse::<u32>() {
                        let cmd = parts[3..].join(" ");
                        let short = Path::new(&cmd)
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or(cmd);
                        list.push(ProcessInfo {
                            pid,
                            cpu: format!("{}%", parts[1]),
                            mem: format!("{}%", parts[2]),
                            command: short,
                        });
                    }
                }
            }
        }
        list
    }
}

pub fn kill_process(pid: u32) -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        Command::new("taskkill")
            .args(["/F", "/PID", &pid.to_string()])
            .status()?;
    }
    #[cfg(not(target_os = "windows"))]
    {
        Command::new("kill")
            .args(["-9", &pid.to_string()])
            .status()?;
    }
    Ok(())
}

pub fn list_running_apps() -> Vec<RunningApp> {
    #[cfg(target_os = "macos")]
    {
        let script = r#"
        tell application "System Events"
            set frontApp to name of first application process whose frontmost is true
            set appNames to name of every application process whose background only is false
            set out to ""
            repeat with a in appNames
                if (a as text) is equal to frontApp then
                    set out to out & "1|" & a & linefeed
                else
                    set out to out & "0|" & a & linefeed
                end if
            end repeat
            return out
        end tell
        "#;
        if let Ok(out) = Command::new("osascript").args(["-e", script]).output() {
            let txt = String::from_utf8_lossy(&out.stdout);
            return txt
                .lines()
                .filter_map(|l| {
                    let (flag, name) = l.split_once('|')?;
                    Some(RunningApp {
                        name: name.trim().to_string(),
                        active: flag == "1",
                    })
                })
                .collect();
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(out) = Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                "Get-Process | Where-Object {$_.MainWindowTitle -ne ''} | Select-Object -Unique ProcessName | ForEach-Object { $_.ProcessName }",
            ])
            .output()
        {
            return String::from_utf8_lossy(&out.stdout)
                .lines()
                .filter(|l| !l.trim().is_empty())
                .map(|l| RunningApp {
                    name: l.trim().to_string(),
                    active: false,
                })
                .collect();
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(out) = Command::new("wmctrl").arg("-l").output() {
            return String::from_utf8_lossy(&out.stdout)
                .lines()
                .filter_map(|l| l.splitn(4, ' ').nth(3))
                .map(|name| RunningApp {
                    name: name.trim().to_string(),
                    active: false,
                })
                .collect();
        }
    }
    Vec::new()
}

pub fn focus_or_launch_app(app_name: &str) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        Command::new("open").args(["-a", app_name]).status()?;
    }
    #[cfg(target_os = "windows")]
    {
        let _ = Command::new("powershell")
            .args(["-NoProfile", "-Command", &format!("Start-Process '{}'", app_name.replace('\'', "''"))])
            .spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let ok = Command::new("wmctrl")
            .args(["-a", app_name])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !ok {
            let _ = Command::new(app_name).spawn();
        }
    }
    Ok(())
}

/// Reads macOS Accessibility Tree (AXUIElement summary) of the frontmost app so AI can
/// see exact button/input names & coordinates instead of guessing purely from pixels.
pub fn read_accessibility_tree() -> String {
    #[cfg(target_os = "macos")]
    {
        let script = r#"
        tell application "System Events"
            set frontProc to first application process whose frontmost is true
            set appName to name of frontProc
            set out to "FrontApp: " & appName & linefeed
            try
                set w to front window of frontProc
                set out to out & "Window: " & (name of w) & linefeed
                set elems to entire contents of w
                set cnt to 0
                repeat with el in elems
                    if cnt >= 35 then exit repeat
                    try
                        set r to role of el
                        if r is in {"AXButton", "AXTextField", "AXTextArea", "AXMenuItem", "AXCheckBox", "AXLink"} then
                            set t to ""
                            try
                                set t to title of el
                            end try
                            if t is "" then
                                try
                                    set t to description of el
                                end try
                            end if
                            if t is not "" then
                                set pos to position of el
                                set sz to size of el
                                set out to out & r & " | " & t & " @(" & (item 1 of pos) & "," & (item 2 of pos) & " " & (item 1 of sz) & "x" & (item 2 of sz) & ")" & linefeed
                                set cnt to cnt + 1
                            end if
                        end if
                    end try
                end repeat
            end try
            return out
        end tell
        "#;
        if let Ok(out) = Command::new("osascript").args(["-e", script]).output() {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return s;
                }
            }
        }
    }
    "Accessibility Tree unavailable (grant Accessibility permission on macOS)".into()
}

/// Cross-platform 24/7 background auto-start:
/// - macOS: ~/Library/LaunchAgents/dev.auraremote.host.plist
/// - Linux: ~/.config/systemd/user/auraremote.service
/// - Windows: Startup folder / Registry Run key
pub fn launch_agent_path() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        home_dir()
            .join("Library")
            .join("LaunchAgents")
            .join("dev.auraremote.host.plist")
    }
    #[cfg(target_os = "linux")]
    {
        home_dir()
            .join(".config")
            .join("systemd")
            .join("user")
            .join("auraremote.service")
    }
    #[cfg(target_os = "windows")]
    {
        home_dir()
            .join("AppData")
            .join("Roaming")
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join("Startup")
            .join("AuraRemote.bat")
    }
}

pub fn install_launch_agent(port: u16, token: &str) -> Result<String> {
    let exe = std::env::current_exe()?;
    let target = launch_agent_path();
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }

    #[cfg(target_os = "macos")]
    {
        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>dev.auraremote.host</string>
  <key>ProgramArguments</key>
  <array>
    <string>{}</string>
    <string>--port</string>
    <string>{}</string>
    <string>--token</string>
    <string>{}</string>
    <string>--no-qr</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <true/>
  <key>StandardOutPath</key>
  <string>/tmp/auraremote.out.log</string>
  <key>StandardErrorPath</key>
  <string>/tmp/auraremote.err.log</string>
</dict>
</plist>
"#,
            exe.display(),
            port,
            token
        );
        std::fs::write(&target, plist)?;
    }

    #[cfg(target_os = "linux")]
    {
        let unit = format!(
            "[Unit]\nDescription=AuraRemote AI P2P Remote Desktop\nAfter=network-online.target\n\n[Service]\nExecStart={} --port {} --token {} --no-qr\nRestart=always\nRestartSec=3\n\n[Install]\nWantedBy=default.target\n",
            exe.display(),
            port,
            token
        );
        std::fs::write(&target, unit)?;
        let _ = Command::new("systemctl")
            .args(["--user", "enable", "--now", "auraremote.service"])
            .status();
    }

    #[cfg(target_os = "windows")]
    {
        let bat = format!(
            "@echo off\r\nstart \"\" /B \"{}\" --port {} --token {} --no-qr\r\n",
            exe.display(),
            port,
            token
        );
        std::fs::write(&target, bat)?;
    }

    Ok(target.to_string_lossy().to_string())
}

pub fn uninstall_launch_agent() -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        let _ = Command::new("systemctl")
            .args(["--user", "disable", "--now", "auraremote.service"])
            .status();
    }
    let p = launch_agent_path();
    if p.exists() {
        std::fs::remove_file(p)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_shell_safety_classifier() {
        assert!(is_dangerous_shell_cmd("sudo rm -rf /tmp/x").is_some());
        assert!(is_dangerous_shell_cmd("shutdown -h now").is_some());
        assert!(is_dangerous_shell_cmd("git status && cargo check").is_none());
    }

    #[test]
    fn test_run_safe_shell_command() {
        let res = run_shell_command("echo auraremote_ok", None).unwrap();
        assert_eq!(res.exit_code, 0);
        assert!(res.stdout.contains("auraremote_ok"));
    }

    #[test]
    fn test_list_directory_works() {
        let tmp = std::env::temp_dir();
        let tmp_str = tmp.to_string_lossy().to_string();
        let (path, entries) = list_directory(Some(&tmp_str)).unwrap();
        assert_eq!(path, tmp_str);
        assert!(entries.len() < 100_000);
    }
}
