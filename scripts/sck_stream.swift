import Foundation
import ScreenCaptureKit
import CoreMedia
import CoreImage
import ImageIO
import UniformTypeIdentifiers

// Ultra-fast, zero-disk, GPU-accelerated ScreenCaptureKit Video + System Audio streamer.
// Binary packet protocol on stdout:
//   [1-byte type][4-byte big-endian length][payload]
//   type 0x01 = GPU-encoded JPEG video frame
//   type 0x02 = 24kHz mono Int16 PCM system audio chunk

final class MediaOutput: NSObject, SCStreamOutput, SCStreamDelegate {
    let ciContext = CIContext(options: [.useSoftwareRenderer: false])
    let quality: CGFloat
    let outHandle = FileHandle.standardOutput
    let writeLock = NSLock()
    private var isEncoding = false

    init(quality: CGFloat) {
        self.quality = quality
    }

    private func writePacket(type: UInt8, payload: Data) {
        var header = Data(capacity: 5)
        header.append(type)
        var len = UInt32(payload.count).bigEndian
        withUnsafeBytes(of: &len) { header.append(contentsOf: $0) }

        writeLock.lock()
        defer { writeLock.unlock() }
        do {
            try outHandle.write(contentsOf: header)
            try outHandle.write(contentsOf: payload)
        } catch {
            exit(0)
        }
    }

    func stream(_ stream: SCStream, didOutputSampleBuffer sampleBuffer: CMSampleBuffer, of type: SCStreamOutputType) {
        if type == .screen {
            guard !isEncoding else { return }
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
            writePacket(type: 0x01, payload: jpegData)
        } else if type == .audio {
            guard let blockBuffer = CMSampleBufferGetDataBuffer(sampleBuffer) else { return }
            var lengthAtOffset = 0
            var totalLength = 0
            var dataPointer: UnsafeMutablePointer<Int8>?
            let status = CMBlockBufferGetDataPointer(
                blockBuffer,
                atOffset: 0,
                lengthAtOffsetOut: &lengthAtOffset,
                totalLengthOut: &totalLength,
                dataPointerOut: &dataPointer
            )
            guard status == kCMBlockBufferNoErr, let ptr = dataPointer, totalLength >= 4 else { return }

            // ScreenCaptureKit outputs Float32 PCM; downsample/convert to compact Int16 mono for low-bandwidth streaming
            let floatCount = totalLength / MemoryLayout<Float>.size
            let floats = ptr.withMemoryRebound(to: Float.self, capacity: floatCount) {
                UnsafeBufferPointer(start: $0, count: floatCount)
            }
            var pcm16 = Data(capacity: floatCount * 2)
            for sample in floats {
                let clamped = max(-1.0, min(1.0, sample))
                var i16 = Int16(clamped * 32767.0).littleEndian
                withUnsafeBytes(of: &i16) { pcm16.append(contentsOf: $0) }
            }
            if !pcm16.isEmpty {
                writePacket(type: 0x02, payload: pcm16)
            }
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
            cfg.capturesAudio = true
            cfg.sampleRate = 24000
            cfg.channelCount = 1

            let output = MediaOutput(quality: CGFloat(qualityInt) / 100.0)
            let stream = SCStream(filter: filter, configuration: cfg, delegate: output)
            let videoQueue = DispatchQueue(label: "auraremote.sck.video", qos: .userInteractive)
            let audioQueue = DispatchQueue(label: "auraremote.sck.audio", qos: .utility)
            try stream.addStreamOutput(output, type: .screen, sampleHandlerQueue: videoQueue)
            try stream.addStreamOutput(output, type: .audio, sampleHandlerQueue: audioQueue)
            try await stream.startCapture()

            while true {
                try await Task.sleep(nanoseconds: 1_000_000_000)
            }
        } catch {
            fputs("ScreenCaptureKit error: \(error.localizedDescription)\n", stderr)
            exit(3)
        }
    }
}
