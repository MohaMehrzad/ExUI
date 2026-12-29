import Foundation
import ImageIO
import UniformTypeIdentifiers
import XCTest

final class PictureTests: XCTestCase {
    private var logo: URL {
        URL(filePath: #filePath).deletingLastPathComponent().deletingLastPathComponent().appending(
            path: "Resources/ExUI.png")
    }

    func testOriginalSmallImageAndInvalidFiles() throws {
        let picture = try Picture.load(logo)
        XCTAssertEqual(picture.mediaType, "image/png")
        XCTAssertEqual(picture.data, try Data(contentsOf: logo).base64EncodedString())
        XCTAssertThrowsError(try Picture.load(logo.deletingLastPathComponent()))
        XCTAssertThrowsError(try Picture.load(try XCTUnwrap(URL(string: "https://example.invalid/image.png"))))
        XCTAssertThrowsError(try Picture.prepare(Data("broken".utf8), name: "invalid.png"))
    }

    func testLargeImageFollowsSizeAndEncodingLimits() throws {
        let context = try XCTUnwrap(
            CGContext(
                data: nil, width: 3000, height: 1500, bitsPerComponent: 8, bytesPerRow: 0,
                space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue))
        context.setFillColor(red: 0, green: 0.3, blue: 1, alpha: 1)
        context.fill(CGRect(x: 0, y: 0, width: 3000, height: 1500))
        let buffer = NSMutableData()
        let destination = try XCTUnwrap(
            CGImageDestinationCreateWithData(buffer, UTType.png.identifier as CFString, 1, nil))
        CGImageDestinationAddImage(destination, try XCTUnwrap(context.makeImage()), nil)
        XCTAssertTrue(CGImageDestinationFinalize(destination))
        let converted = try Picture.prepare(buffer as Data, name: "example.png")
        let decoded = try XCTUnwrap(Data(base64Encoded: converted.data))
        XCTAssertEqual(converted.mediaType, "image/jpeg")
        XCTAssertLessThanOrEqual(decoded.count, 5 * 1024 * 1024)
        let source = try XCTUnwrap(CGImageSourceCreateWithData(decoded as CFData, nil))
        let output = try XCTUnwrap(CGImageSourceCreateImageAtIndex(source, 0, nil))
        XCTAssertEqual(output.width, 2000)
        XCTAssertEqual(output.height, 1000)
    }

    @MainActor func testRestoredImagesUseOnlyInlineData() async throws {
        let original = try Picture.load(logo)
        let message = try XCTUnwrap(
            Message(
                record: .object([
                    "type": .string("user"), "uuid": .string("image-row"),
                    "message": .object([
                        "content": .array([
                            .object([
                                "type": .string("image"),
                                "source": .object([
                                    "type": .string("base64"),
                                    "media_type": .string("image/png"), "data": .string(original.data),
                                ]),
                            ]),
                            .object([
                                "type": .string("image"),
                                "source": .object([
                                    "type": .string("url"),
                                    "url": .string("https://example.invalid/photo.jpg"),
                                ]),
                            ]),
                        ])
                    ]),
                ])))
        XCTAssertEqual(message.pictures.count, 1)
        XCTAssertEqual(message.text, "Image attachment")
        let thumbnail = await message.pictures.first?.preview(maxSize: 48)
        XCTAssertEqual(thumbnail?.width, 48)
        let invalid = Picture(name: "invalid", mediaType: "image/jpeg", data: original.data)
        let missing = await invalid.preview(maxSize: 48)
        XCTAssertNil(missing)
    }
}
