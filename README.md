# ✦ AuraRemote — Phần Mềm Điều Khiển Máy Tính P2P Tích Hợp AI & Deep OS

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Written%20in-Rust-orange.svg)](https://www.rust-lang.org/)
[![Size](https://img.shields.io/badge/App%20Size-4.1%20MB-brightgreen.svg)]()
[![Speed](https://img.shields.io/badge/macOS%20GPU-30--60%20FPS-38bdf8.svg)]()

**AuraRemote** là phần mềm điều khiển máy tính từ xa **siêu nhẹ (4.1 MB)**, kết nối **P2P trực tiếp qua Tailscale hoặc mạng LAN** (không qua server trung gian), điều khiển ngay trên **trình duyệt điện thoại / máy tính bảng / PC** mà không cần cài app client — tích hợp đầy đủ **AI Computer Use (GUI + CLI)** và **Điều khiển sâu cấp hệ điều hành (Deep OS)**.

---

## ✨ Tính năng nổi bật

* **⚡ Truyền hình ảnh GPU 30–60 FPS siêu mượt:** Dùng Apple **ScreenCaptureKit + Metal GPU** (không ghi ổ cứng, không tồn đọng frame với kênh `watch` zero-lag), có 4 chế độ tốc độ (*60 FPS / 30 FPS / Tiết kiệm 4G / Sắc nét Code*).
* **🔒 Bảo mật tuyệt đối (Zero Cloud Relay & Auto-HTTPS):** Tự sinh chứng chỉ TLS/WSS cục bộ cho `localhost`, LAN và Tailscale, xác thực bằng **Pairing PIN + QR Code** để dùng được cả Micro giọng nói & Clipboard trên điện thoại.
* **🤖 AI Hybrid Agent (GUI + OS Shell + Accessibility Tree):**
  * Ra lệnh bằng **chữ hoặc giọng nói (🎤 Voice-to-Action)**.
  * AI kết hợp nhìn màn hình + đọc **cây giao diện hệ điều hành (Accessibility Tree)** + chạy thẳng **lệnh Shell** khi cần tốc độ.
  * **🛡️ Safety Guard (Human-in-the-loop):** Tự động chặn và bật popup hỏi xác nhận trên điện thoại trước mọi thao tác nhạy cảm (`rm -rf`, `sudo`, xóa file, tắt máy, thanh toán...).
* **💻 Điều khiển sâu cấp Hệ điều hành (Deep OS):**
  * **Remote Native Terminal:** Chạy lệnh `zsh`/`bash`/`powershell` trực tiếp không cần mở cửa sổ Terminal.
  * **Quản lý File 2 chiều & Đồng bộ Clipboard:** Tải file lên/xuống giữa điện thoại và máy Host, đồng bộ Copy/Paste 1 chạm.
  * **Trung tâm Hệ thống:** Xem CPU/RAM/Pin thời gian thực, chỉnh âm lượng, khóa máy/tắt màn hình, chuyển nhanh ứng dụng, Force Kill tiến trình, và cài **LaunchAgent chạy ngầm 24/7**.
* **🎯 AI Vision, Watchdog, Smart Macros & Privacy Blur:**
  * **Khoanh vùng hỏi AI (Circle-to-Ask / Instant OCR):** Khoanh 1 vùng trên màn hình để copy chữ, dịch tiếng Việt hoặc giải thích lỗi code.
  * **Smart Mobile Focus:** 1 chạm tự động zoom vào vùng đang thao tác + gợi ý phím tắt phù hợp trên điện thoại.
  * **AI Watchdog:** Canh màn hình tiết kiệm tài nguyên (chỉ gọi AI khi khung hình thay đổi) và gửi thông báo khi build xong / có lỗi đỏ.
  * **AI Privacy Blur & Smart ROI:** Tự phát hiện & làm mờ mật khẩu/API key; ưu tiên độ nét vùng chữ/code khi mạng yếu.
* **🧠 Hybrid AI linh hoạt:** Hỗ trợ **Local AI 100% offline** (Ollama, LM Studio, Apple MLX) lẫn **Cloud AI BYOK** (Google Gemini, OpenAI, Anthropic Claude).

---

## 📸 Hình ảnh giao diện & Hướng dẫn sử dụng

### 1. Ghép nối nhanh bằng mã QR hoặc Pairing PIN
Mở ứng dụng trên máy Host để lấy mã QR / link kết nối. Quét bằng điện thoại hoặc nhập mã PIN 6 số để vào thẳng màn hình điều khiển.

![Màn hình ghép nối P2P bảo mật bằng PIN và QR Code](docs/screenshots/01-auth-pairing.png)

---

### 2. Điều khiển trực tiếp GPU 30–60 FPS & AI Hybrid Agent
* **Thanh công cụ trên cùng:** Chọn màn hình (Multi-Monitor), xem chỉ số thực tế **`FPS • KB`**, và các nút thao tác nhanh **🎯 Khoanh AI**, **🕶️ Che mờ**, **🔍 Focus**, **⌨️ Phím**.
* **Tab 🤖 AI Agent:** Nhập lệnh hoặc bấm **🎤** để ra lệnh bằng giọng nói. Bấm **↻ Quét UI** để xem cây **Accessibility Tree** thật của ứng dụng đang mở.

![Màn hình điều khiển chính GPU 29 FPS và AI Hybrid Agent](docs/screenshots/02-workspace-ai-agent.png)

---

### 3. Remote Native Terminal (Chạy lệnh hệ thống tức thì)
Chuyển sang tab **💻 Terminal** để chạy trực tiếp các lệnh shell (`git`, `cargo`, `df -h`, `uptime`, ...) ngay trên trình duyệt mà không tốn băng thông vẽ màn hình — có sẵn các nút lệnh nhanh và lớp bảo vệ **Safety Guard**.

![Tab Remote Native Terminal chạy lệnh hệ thống trực tiếp](docs/screenshots/03-remote-terminal.png)

---

### 4. Trung tâm Điều khiển Hệ thống (Deep OS Control)
Tab **⚙️ Hệ thống** hiển thị thông số **CPU Load, RAM, Pin, Hệ điều hành** theo thời gian thực; cho phép trượt chỉnh **Âm lượng**, **🔒 Khóa máy / 🌙 Tắt màn / ☀️ Đánh thức**, bật **🚀 LaunchAgent tự chạy nền 24/7**, **chuyển/mở nhanh ứng dụng**, và **Force Kill** tiến trình bị treo.

![Tab Hệ thống hiển thị CPU, RAM, Pin, Âm lượng và App Switcher](docs/screenshots/04-system-control.png)

---

### 5. Cài đặt Hybrid AI (Local / Cloud) & Chế độ tốc độ GPU
Vào tab **🔧 Cài đặt** để:
* Chọn chế độ tốc độ: **🚀 Siêu mượt 60 FPS**, **⚡ Cân bằng 30 FPS**, **📶 Tiết kiệm 4G**, hoặc **🔍 Sắc nét Code**.
* Chuyển đổi linh hoạt giữa **Local AI** (Ollama / LM Studio / Apple MLX) và **Cloud AI** (Gemini / OpenAI / Claude), bật/tắt **Safety Guard**, **Smart ROI** và **AI Privacy Blur**.

![Bảng cài đặt Hybrid AI và chế độ tốc độ GPU](docs/screenshots/05-hybrid-ai-settings.png)

---

### 6. Giao diện Điện thoại Xoay ngang Toàn màn hình (iOS & Android)
Khi xoay ngang điện thoại, toàn bộ thanh công cụ tự động thu gọn thành **1 nút tròn trong suốt nhỏ ở góc trên phải (`● FPS ☰`, cao 32px)** để **98% diện tích hiển thị là màn hình máy tính sắc nét**.

![Giao diện điện thoại xoay ngang toàn màn hình siêu gọn](docs/screenshots/06-mobile-landscape.png)

---

### 7. Chuột ảo toàn màn hình siêu gọn cho Điện thoại (1-Hand Virtual Trackpad)
Bật **🖱️ Chuột ảo** để biến **toàn bộ màn hình thành bàn di chuột cảm ứng mượt** (vuốt ngón tay bất cứ đâu để di chuột, chạm để Click). Phía dưới chỉ nổi **thanh pill mờ 32px** (`Trái • 2× • Phải • ✕`) không hề che khuất nội dung.

![Chế độ Chuột ảo toàn màn hình siêu gọn trên điện thoại xoay ngang](docs/screenshots/07-mobile-trackpad.png)

---

## 🚀 Cài đặt & Khởi chạy nhanh

### Yêu cầu
* Rust toolchain (`rustc` & `cargo`).
* Trên macOS (Apple Silicon / Intel, macOS 13+): có sẵn `swiftc` (Xcode Command Line Tools) để biên dịch bộ tăng tốc GPU ScreenCaptureKit (`100 KB`).

### 1. Biên dịch từ mã nguồn
```bash
git clone https://github.com/nguyentatkiem/auraremote.git
cd auraremote

# Biên dịch bản phát hành tối ưu kích thước (Rust)
cargo build --release

# (macOS) Biên dịch thêm bộ tăng tốc GPU ScreenCaptureKit 30-60 FPS
swiftc -O -parse-as-library scripts/sck_stream.swift -o target/release/auraremote-sck

# Khởi chạy
./target/release/auraremote
```

### 2. Đóng gói thành ứng dụng macOS (`AuraRemote.app`)
```bash
bash scripts/package_macos_app.sh
# Ứng dụng hoàn chỉnh (~4.1 MB) nằm tại: dist/AuraRemote.app
```

### 3. Tùy chọn dòng lệnh (Điều khiển từ xa qua Internet 4G/5G!)
```bash
# Chạy trên LAN / Tailscale
./target/release/auraremote --port 7443 --token 123456

# 🌐 Chạy qua Internet 4G/5G tức thì (Cloudflare Quick Tunnel miễn phí + QR Internet)
./target/release/auraremote --internet

# 🔗 Giữ tên miền cố định vĩnh viễn (Cloudflare Named Tunnel — không đổi link khi restart)
./target/release/auraremote --tunnel-token <CLOUDFLARE_TOKEN> --public-url https://mac.tenmienban.com
```

### 4. Phiên bản App Điện thoại (iOS & Android) — Có sẵn 📷 Quét mã QR!
* **App Native Flutter (`mobile/`):** Có sẵn **📷 Camera Quét mã QR** (quét trực tiếp từ thanh Menu Bar macOS là tự lưu Host + PIN và vào điều khiển trong 1 giây), **🔊 Nghe âm thanh hệ thống từ máy Mac**, xoay ngang toàn màn hình & chuột ảo siêu gọn.
* Tải sẵn file cài đặt **Android (`AuraRemote-android.apk`)**, **macOS (`AuraRemote-macos-arm64.zip` — App Menu Bar không hiện cửa sổ Terminal)**, **Windows** và **Linux** ngay tại mục **GitHub Releases**!

### 5. Cấp quyền trên macOS
Để truyền màn hình thật ở 30–60 FPS và điều khiển chuột/bàn phím từ xa, hãy cấp quyền cho Terminal (hoặc `AuraRemote.app`) tại:
* **System Settings → Privacy & Security → Screen Recording**
* **System Settings → Privacy & Security → Accessibility**

---

## 🧪 Kiểm thử tự động
```bash
cargo test
```
Toàn bộ **14 bài kiểm thử (10 unit tests + 4 bộ integration tests)** kiểm chứng: xác thực PIN/Token, Auto-TLS, Multi-Monitor, Privacy Blur & che API key, Smart ROI, Watchdog, Smart Macros, Safety Guard, Remote Shell, File Manager và System Stats.

---

## 📄 Giấy phép
Phát hành miễn phí theo giấy phép **MIT** — xem chi tiết tại [LICENSE](LICENSE).
