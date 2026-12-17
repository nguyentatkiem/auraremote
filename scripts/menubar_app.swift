import Cocoa
import CoreImage

// Native macOS Menu Bar Host Controller for AuraRemote v1.0
// Runs quietly in the top-right macOS Menu Bar (zero Terminal windows!) with a crisp QR Code popover.

final class MenuBarController: NSObject, NSApplicationDelegate {
    private var statusItem: NSStatusItem!
    private var popover: NSPopover!
    private var hostProcess: Process?

    private var internetEnabled = false
    private var currentPin = String(format: "%06d", Int.random(in: 100000...999999))
    private var currentUrl = "http://127.0.0.1:7443"

    private let statusLabel = NSTextField(labelWithString: "Đang khởi động AuraRemote...")
    private let urlLabel = NSTextField(labelWithString: "")
    private let qrImageView = NSImageView()
    private let internetSwitch = NSButton(checkboxWithTitle: "🌐 Bật Internet 4G/5G (Cloudflare Tunnel)", target: nil, action: nil)

    func applicationDidFinishLaunching(_ notification: Notification) {
        statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        if let btn = statusItem.button {
            btn.title = "✦ Aura"
            btn.action = #selector(togglePopover)
            btn.target = self
        }

        popover = NSPopover()
        popover.contentSize = NSSize(width: 320, height: 420)
        popover.behavior = .transient
        popover.contentViewController = buildPopoverViewController()

        startHostProcess()
    }

    func applicationWillTerminate(_ notification: Notification) {
        hostProcess?.terminate()
    }

    private func buildPopoverViewController() -> NSViewController {
        let vc = NSViewController()
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 320, height: 420))

        let title = NSTextField(labelWithString: "✦ AuraRemote v1.0")
        title.font = .systemFont(ofSize: 16, weight: .bold)
        title.frame = NSRect(x: 18, y: 382, width: 284, height: 24)
        root.addSubview(title)

        statusLabel.font = .systemFont(ofSize: 12, weight: .medium)
        statusLabel.textColor = .secondaryLabelColor
        statusLabel.frame = NSRect(x: 18, y: 360, width: 284, height: 18)
        root.addSubview(statusLabel)

        qrImageView.frame = NSRect(x: 65, y: 162, width: 190, height: 190)
        qrImageView.imageScaling = .scaleProportionallyUpOrDown
        qrImageView.wantsLayer = true
        qrImageView.layer?.backgroundColor = NSColor.white.cgColor
        qrImageView.layer?.cornerRadius = 12
        root.addSubview(qrImageView)

        urlLabel.font = .monospacedSystemFont(ofSize: 10.5, weight: .regular)
        urlLabel.textColor = .systemBlue
        urlLabel.alignment = .center
        urlLabel.lineBreakMode = .byTruncatingMiddle
        urlLabel.frame = NSRect(x: 14, y: 132, width: 292, height: 22)
        root.addSubview(urlLabel)

        internetSwitch.target = self
        internetSwitch.action = #selector(onToggleInternet)
        internetSwitch.frame = NSRect(x: 18, y: 100, width: 284, height: 24)
        root.addSubview(internetSwitch)

        let copyBtn = NSButton(title: "📋 Copy link kết nối", target: self, action: #selector(onCopyUrl))
        copyBtn.bezelStyle = .rounded
        copyBtn.frame = NSRect(x: 18, y: 58, width: 138, height: 32)
        root.addSubview(copyBtn)

        let openBtn = NSButton(title: "🌐 Mở trình duyệt", target: self, action: #selector(onOpenBrowser))
        openBtn.bezelStyle = .rounded
        openBtn.frame = NSRect(x: 164, y: 58, width: 138, height: 32)
        root.addSubview(openBtn)

        let restartBtn = NSButton(title: "↻ Khởi động lại", target: self, action: #selector(onRestart))
        restartBtn.bezelStyle = .rounded
        restartBtn.frame = NSRect(x: 18, y: 18, width: 138, height: 30)
        root.addSubview(restartBtn)

        let quitBtn = NSButton(title: "✕ Thoát", target: self, action: #selector(onQuit))
        quitBtn.bezelStyle = .rounded
        quitBtn.frame = NSRect(x: 164, y: 18, width: 138, height: 30)
        root.addSubview(quitBtn)

        vc.view = root
        return vc
    }

    private func startHostProcess() {
        hostProcess?.terminate()
        hostProcess = nil

        let bundleDir = Bundle.main.executableURL?.deletingLastPathComponent()
            ?? URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
        let hostBin = bundleDir.appendingPathComponent("auraremote-bin")

        let proc = Process()
        proc.executableURL = hostBin
        var args = ["--port", "7443", "--token", currentPin, "--no-tls", "--no-qr"]
        if internetEnabled {
            args.append("--internet")
        }
        proc.arguments = args

        let pipe = Pipe()
        proc.standardOutput = pipe
        proc.standardError = pipe

        pipe.fileHandleForReading.readabilityHandler = { [weak self] handle in
            let data = handle.availableData
            guard !data.isEmpty, let text = String(data: data, encoding: .utf8) else { return }
            self?.parseHostOutput(text)
        }

        do {
            try proc.run()
            hostProcess = proc
            DispatchQueue.main.async {
                self.statusLabel.stringValue = self.internetEnabled
                    ? "⏳ Đang mở đường hầm Internet 4G/5G... (PIN: \(self.currentPin))"
                    : "🟢 Đang chạy • Port 7443 • PIN: \(self.currentPin)"
            }
        } catch {
            DispatchQueue.main.async {
                self.statusLabel.stringValue = "❌ Lỗi khởi chạy: \(error.localizedDescription)"
            }
        }
    }

    private func parseHostOutput(_ text: String) {
        for line in text.components(separatedBy: .newlines) {
            if line.contains("Internet   : https://") {
                if let url = line.components(separatedBy: "Internet   : ").last?.trimmingCharacters(in: .whitespaces) {
                    updateUrl(url, status: "🌐 Online qua Internet 4G/5G • PIN: \(currentPin)")
                }
            } else if !internetEnabled && line.contains("LAN URL    : http") {
                if let url = line.components(separatedBy: "LAN URL    : ").last?.trimmingCharacters(in: .whitespaces) {
                    updateUrl(url, status: "🟢 Online LAN Wi-Fi • PIN: \(currentPin)")
                }
            }
        }
    }

    private func updateUrl(_ url: String, status: String) {
        DispatchQueue.main.async {
            self.currentUrl = url
            self.urlLabel.stringValue = url
            self.statusLabel.stringValue = status
            self.qrImageView.image = self.generateQR(from: url)
        }
    }

    private func generateQR(from string: String) -> NSImage? {
        guard let data = string.data(using: .utf8),
              let filter = CIFilter(name: "CIQRCodeGenerator") else { return nil }
        filter.setValue(data, forKey: "inputMessage")
        filter.setValue("M", forKey: "inputCorrectionLevel")
        guard let ciImg = filter.outputImage else { return nil }
        let scaled = ciImg.transformed(by: CGAffineTransform(scaleX: 8, y: 8))
        let rep = NSCIImageRep(ciImage: scaled)
        let nsImg = NSImage(size: rep.size)
        nsImg.addRepresentation(rep)
        return nsImg
    }

    @objc private func togglePopover() {
        guard let btn = statusItem.button else { return }
        if popover.isShown {
            popover.performClose(nil)
        } else {
            popover.show(relativeTo: btn.bounds, of: btn, preferredEdge: .minY)
            NSApp.activate(ignoringOtherApps: true)
        }
    }

    @objc private func onToggleInternet() {
        internetEnabled = (internetSwitch.state == .on)
        startHostProcess()
    }

    @objc private func onCopyUrl() {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(currentUrl, forType: .string)
        statusLabel.stringValue = "📋 Đã copy link vào Clipboard!"
    }

    @objc private func onOpenBrowser() {
        if let u = URL(string: currentUrl) {
            NSWorkspace.shared.open(u)
        }
    }

    @objc private func onRestart() {
        currentPin = String(format: "%06d", Int.random(in: 100000...999999))
        startHostProcess()
    }

    @objc private func onQuit() {
        hostProcess?.terminate()
        NSApp.terminate(nil)
    }
}

let app = NSApplication.shared
let delegate = MenuBarController()
app.delegate = delegate
app.setActivationPolicy(.accessory)
app.run()
