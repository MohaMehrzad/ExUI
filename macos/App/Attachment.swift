import SwiftUI
import UniformTypeIdentifiers

struct PastedPicture: Transferable {
    let bytes: Data
    static var transferRepresentation: some TransferRepresentation {
        DataRepresentation(importedContentType: .image) { data in PastedPicture(bytes: data) }
    }
}

struct Attachment: View {
    let picture: Picture
    var size: CGFloat = 40
    @State private var showPreview = false

    var body: some View {
        Button {
            showPreview = true
        } label: {
            ScaledPicture(picture: picture, limit: Int(size * 2))
                .frame(width: size, height: size)
                .clipShape(RoundedRectangle(cornerRadius: 8))
        }.buttonStyle(.plain).accessibilityLabel("Preview \(picture.name)")
            .sheet(isPresented: $showPreview) {
                VStack(spacing: 16) {
                    HStack {
                        Text(picture.name).lineLimit(1).truncationMode(.middle)
                        Spacer()
                        Button("Done") { showPreview = false }.keyboardShortcut(.cancelAction)
                    }
                    ScaledPicture(picture: picture, limit: Picture.maximumSide)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }.padding(20).frame(width: 710, height: 510)
            }
    }
}

private struct ScaledPicture: View {
    let picture: Picture
    let limit: Int
    @State private var bitmap: CGImage?
    @State private var failed = false

    var body: some View {
        ZStack {
            if let bitmap {
                Image(decorative: bitmap, scale: 1).resizable().scaledToFit()
            } else if failed {
                Image(systemName: "photo.badge.exclamationmark").help("Image preview unavailable")
            } else {
                ProgressView().controlSize(.small)
            }
        }.task(id: picture.id) {
            bitmap = nil
            failed = false
            let image = await picture.preview(maxSize: limit)
            if !Task.isCancelled {
                bitmap = image
                failed = image == nil
            }
        }
    }
}
