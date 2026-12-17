# AuraRemote — AI-Powered P2P Remote Desktop (MIT)

Ultra-lightweight, clean-room **P2P Remote Desktop** built in **Rust** with an embedded zero-dependency Web UI. Connects directly over **Tailscale** or **LAN** with zero cloud relay and integrates a full **Hybrid AI** suite.

## Features
- **Zero-Install Browser Client:** Embedded directly inside a single native Rust binary. Scan the terminal QR code from any phone, tablet, or desktop browser.
- **Hybrid AI Engine (Privacy-first):**
  - **Local AI (100% offline):** Ollama, LM Studio, Apple MLX (OpenAI-compatible Vision API).
  - **Cloud AI (BYOK):** Google Gemini, OpenAI, Anthropic Claude.
- **AI Computer Use (Voice & Chat):** Natural language & voice commands (`Web Speech API`) that view your screen and operate mouse/keyboard automatically.
- **Human-in-the-loop Safety Guard:** Automatically intercepts destructive/sensitive actions (`rm -rf`, `sudo`, delete, payment, external email) and prompts for approval in your browser before execution.
- **Circle-to-Ask & Instant OCR:** Drag a box on the remote screen to copy text (OCR), translate to Vietnamese, or explain code/error logs.
- **Smart Mobile Focus:** 1-tap AI zoom onto the active terminal/editor/dialog + contextual mobile shortcut bar.
- **AI Watchdog:** Frame-diff triggered monitoring (only calls AI when the screen actually changes) with browser push notifications.
- **Smart Semantic Macros & Session Digest:** Record & replay desktop workflows and export secret-redacted Markdown session summaries.
- **AI Privacy Blur & Smart ROI Encoding:** Auto-blur passwords/API keys and dynamically boost JPEG sharpness for text/code regions on low-bandwidth networks.

## Build & Run

```bash
cargo build --release
./target/release/auraremote
```

Options:
```bash
auraremote --port 7443 --token 123456
```

### macOS Permissions
For live desktop streaming and remote mouse/keyboard control on macOS, grant your terminal (or binary) permissions in:
- **System Settings → Privacy & Security → Screen Recording**
- **System Settings → Privacy & Security → Accessibility**

## License
MIT License — 100% clean-room implementation.
