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
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/"))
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
    Ok(())
}

pub fn power_action(action: &str) -> Result<String> {
    #[cfg(target_os = "macos")]
    match action {
        "lock" => {
            // Lock screen cleanly via CGSession / System Events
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
    #[cfg(not(target_os = "macos"))]
    {
        let _ = action;
        Ok("Power action acknowledged".into())
    }
}

pub fn list_top_processes() -> Vec<ProcessInfo> {
    let mut list = Vec::new();
    if let Ok(out) = Command::new("ps")
        .args(["-Ao", "pid,pcpu,pmem,comm", "-r"])
        .output()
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

pub fn kill_process(pid: u32) -> Result<()> {
    Command::new("kill")
        .args(["-9", &pid.to_string()])
        .status()?;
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
    Vec::new()
}

pub fn focus_or_launch_app(app_name: &str) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        Command::new("open").args(["-a", app_name]).status()?;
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

/// macOS LaunchAgent 24/7 background auto-start
pub fn launch_agent_path() -> PathBuf {
    home_dir()
        .join("Library")
        .join("LaunchAgents")
        .join("dev.auraremote.host.plist")
}

pub fn install_launch_agent(port: u16, token: &str) -> Result<String> {
    let exe = std::env::current_exe()?;
    let plist_path = launch_agent_path();
    if let Some(parent) = plist_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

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

    std::fs::write(&plist_path, plist)?;
    Ok(plist_path.to_string_lossy().to_string())
}

pub fn uninstall_launch_agent() -> Result<()> {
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
        let (path, entries) = list_directory(Some("/tmp")).unwrap();
        assert_eq!(path, "/tmp");
        assert!(entries.len() < 100_000);
    }
}
