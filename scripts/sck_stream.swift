import Foundation
import ScreenCaptureKit
import CoreMedia
import CoreImage
import ImageIO
import UniformTypeIdentifiers

// Ultra-fast, zero-disk, GPU-accelerated ScreenCaptureKit frame streamer for AuraRemote.
// Streams length-prefixed JPEG frames ([4-byte big-endian length][JPEG bytes]) to stdout.

final class FrameOutput: NSObject, SCStreamOutput, SCStreamDelegate {
    let ciContext = CIContext(options: [.useSoftwareRenderer: false])
    var quality: CGFloat
    let outHandle = FileHandle.standardOutput
    private var isEncoding = false

    init(quality: CGFloat) {
        self.quality = quality
    }

    func stream(_ stream: SCStream, didOutputSampleBuffer sampleBuffer: CMSampleBuffer, of type: SCStreamOutputType) {
        guard type == .screen, !isEncoding else { return }
        guard let pixelBuffer = CMSampleBufferGetImageBuffer(sampleBuffer) else { return }

        isEncoding = true
        defer { isEncoding = false }

        let ciImage = CIImage(cvPixelBuffer: pixelBuffer)
        let colorSpace = CGColorSpaceCreateDeviceRGB()
        guard let jpegData = ciContext.jpegRepresentation(
            of: ciImage,
            colorSpace: colorSpace,
            options: [kCGImageDestinationLossyCompressionQuality as CIImageRepresentationOption: quality]
        ) else {
            return
        }

        var len = UInt32(jpegData.count).bigEndian
        let header = Data(bytes: &len, count: 4)
        do {
            try outHandle.write(contentsOf: header)
            try outHandle.write(contentsOf: jpegData)
        } catch {
            exit(0)
        }
    }

    func stream(_ stream: SCStream, didStopWithError error: Error) {
        fputs("SCStream stopped: \(error.localizedDescription)\n", stderr)
        exit(1)
    }
}

@main
struct AuraSckStreamer {
    static func main() async {
        let args = CommandLine.arguments
        let displayIndex = args.count > 1 ? max(1, Int(args[1]) ?? 1) : 1
        let targetWidth = args.count > 2 ? max(320, Int(args[2]) ?? 1280) : 1280
        let fps = args.count > 3 ? max(1, min(60, Int(args[3]) ?? 30)) : 30
        let qualityInt = args.count > 4 ? max(25, min(95, Int(args[4]) ?? 65)) : 65

        do {
            let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
            guard !content.displays.isEmpty else {
                fputs("No displays found\n", stderr)
                exit(2)
            }
            let idx = min(displayIndex - 1, content.displays.count - 1)
            let display = content.displays[idx]

            let aspect = Double(display.height) / Double(max(1, display.width))
            let scaledHeight = max(2, Int((Double(targetWidth) * aspect).rounded()) & ~1)

            let filter = SCContentFilter(display: display, excludingWindows: [])
            let cfg = SCStreamConfiguration()
            cfg.width = targetWidth
            cfg.height = scaledHeight
            cfg.minimumFrameInterval = CMTime(value: 1, timescale: CMTimeScale(fps))
            cfg.queueDepth = 2
            cfg.showsCursor = true
            cfg.pixelFormat = kCVPixelFormatType_32BGRA

            let output = FrameOutput(quality: CGFloat(qualityInt) / 100.0)
            let stream = SCStream(filter: filter, configuration: cfg, delegate: output)
            let queue = DispatchQueue(label: "auraremote.sck.capture", qos: .userInteractive)
            try stream.addStreamOutput(output, type: .screen, sampleHandlerQueue: queue)
            try await stream.startCapture()

            // Keep alive until parent closes stdout or sends SIGTERM
            while true {
                try await Task.sleep(nanoseconds: 1_000_000_000)
            }
        } catch {
            fputs("ScreenCaptureKit error: \(error.localizedDescription)\n", stderr)
            exit(3)
        }
    }
}
