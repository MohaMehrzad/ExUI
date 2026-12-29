import Foundation
import ImageIO
import UniformTypeIdentifiers

extension Picture {
    static let maximumCount = 10
    static let maximumBytes = 5 * 1024 * 1024
    static let maximumSide = 2000
    static let allowedTypes = ["image/png", "image/jpeg", "image/gif", "image/webp"]

    private static func render(_ source: CGImageSource, limit: Int) -> CGImage? {
        let settings: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: limit,
        ]
        return CGImageSourceCreateThumbnailAtIndex(source, 0, settings as CFDictionary)
    }

    private static func prepare(_ source: CGImageSource?, name: String, original: Data?) throws -> Picture {
        guard let source, let identifier = CGImageSourceGetType(source) as String?,
            let type = UTType(identifier), type.conforms(to: .image),
            let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
            let width = properties[kCGImagePropertyPixelWidth] as? Int,
            let height = properties[kCGImagePropertyPixelHeight] as? Int, width > 0, height > 0,
            let image = render(source, limit: maximumSide)
        else {
            throw BackendError.invalid("ExUI couldn’t read \(name) as an image.")
        }
        if let media = type.preferredMIMEType, allowedTypes.contains(media), let original,
            original.count <= maximumBytes, max(width, height) <= maximumSide
        {
            return Picture(name: name, mediaType: media, data: original.base64EncodedString())
        }
        // Use one oriented frame, at the same size and quality steps as web/lib/images.ts.
        for quality in [0.9, 0.8, 0.65, 0.5] {
            let buffer = NSMutableData()
            guard let target = CGImageDestinationCreateWithData(buffer, UTType.jpeg.identifier as CFString, 1, nil)
            else { throw BackendError.invalid("JPEG encoding is unavailable.") }
            let options = [kCGImageDestinationLossyCompressionQuality: quality] as CFDictionary
            CGImageDestinationAddImage(target, image, options)
            guard CGImageDestinationFinalize(target) else { continue }
            if buffer.length <= maximumBytes {
                return Picture(name: name, mediaType: "image/jpeg", data: (buffer as Data).base64EncodedString())
            }
        }
        throw BackendError.invalid("\(name) is too large to send.")
    }

    static func prepare(_ bytes: Data, name: String) throws -> Picture {
        try prepare(CGImageSourceCreateWithData(bytes as CFData, nil), name: name, original: bytes)
    }

    static func load(_ file: URL) throws -> Picture {
        guard file.isFileURL, (file.host() ?? "").isEmpty else {
            throw BackendError.invalid("Choose an image on this Mac.")
        }
        let scoped = file.startAccessingSecurityScopedResource()
        defer { if scoped { file.stopAccessingSecurityScopedResource() } }
        let properties = try file.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey])
        guard properties.isRegularFile == true else { throw BackendError.invalid("Choose an image file.") }
        if let size = properties.fileSize, size <= maximumBytes {
            let input = try FileHandle(forReadingFrom: file)
            defer { try? input.close() }
            if let bytes = try input.read(upToCount: maximumBytes + 1), bytes.count <= maximumBytes {
                return try prepare(bytes, name: file.lastPathComponent)
            }
        }
        return try prepare(
            CGImageSourceCreateWithURL(file as CFURL, nil), name: file.lastPathComponent, original: nil)
    }

    @concurrent func preview(maxSize: Int) async -> CGImage? {
        guard !Task.isCancelled, data.utf8.count <= 7 * 1024 * 1024, Self.allowedTypes.contains(mediaType),
            let bytes = Data(base64Encoded: data), bytes.count <= Self.maximumBytes,
            let source = CGImageSourceCreateWithData(bytes as CFData, nil),
            let id = CGImageSourceGetType(source) as String?, UTType(id)?.preferredMIMEType == mediaType
        else { return nil }
        return Self.render(source, limit: max(1, min(Self.maximumSide, maxSize)))
    }
}
