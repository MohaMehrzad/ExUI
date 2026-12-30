import CoreText
import SwiftUI

enum Theme: String, CaseIterable, Identifiable {
    case light = "Light"
    case dark = "Dark"
    case system = "System"
    var id: Self { self }
    var scheme: ColorScheme? {
        switch self {
        case .light: .light
        case .dark: .dark
        case .system: nil
        }
    }
}

enum Surface: String, CaseIterable, Identifiable {
    case automatic = "Auto"
    case liquid = "Liquid"
    case frosted = "Frosted"
    case solid = "Solid"
    var id: Self { self }
}

enum Brand {
    static func registerFonts() {
        for name in ["PlusJakartaSans", "GeistMono-Regular"] {
            if let url = Bundle.main.url(forResource: name, withExtension: "ttf") {
                CTFontManagerRegisterFontsForURL(url as CFURL, .process, nil)
            }
        }
    }
    static func font(_ size: CGFloat = 14, _ weight: Font.Weight = .regular) -> Font {
        let suffix =
            switch weight {
            case .medium: "_Medium"
            case .semibold: "_SemiBold"
            case .bold: "_Bold"
            default: ""
            }
        return .custom("PlusJakartaSans-Regular" + suffix, size: size, relativeTo: .body)
    }
    // These PNGs come from the web artwork and live outside an asset catalog.
    @MainActor static let logo = artwork("ExUI", fallback: "terminal.fill")
    @MainActor static let project = artwork("ProjectMark", fallback: "folder.fill")

    @MainActor private static func artwork(_ name: String, fallback: String) -> Image {
        guard let url = Bundle.main.url(forResource: name, withExtension: "png"),
            let icon = NSImage(contentsOf: url)
        else { return Image(systemName: fallback) }
        return Image(nsImage: icon).renderingMode(.original)
    }
    static let muted = Color.primary.opacity(0.72)
    static let warning = Color(
        nsColor: NSColor(name: nil) { appearance in
            appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
                ? NSColor(srgbRed: 1, green: 0.70, blue: 0.34, alpha: 1)
                : NSColor(srgbRed: 0.64, green: 0.28, blue: 0.01, alpha: 1)
        })
    static let accent = Color(red: 0.09, green: 0.38, blue: 0.82)
    static let gauge = Color(red: 0.15, green: 0.44, blue: 0.86)
    static let weekly = Color(red: 0.08, green: 0.53, blue: 0.47)
    static let sidebarWidth: CGFloat = 260
    static let composerWidth: CGFloat = 780
    static func field(_ dark: Bool) -> Color {
        dark ? Color(red: 0.063, green: 0.071, blue: 0.082) : Color(red: 0.977, green: 0.977, blue: 0.973)
    }
}

struct WorkspaceField: View {
    @Environment(\.colorScheme) private var scheme
    var body: some View {
        GeometryReader { proxy in
            let dark = scheme == .dark
            let size = max(proxy.size.width, proxy.size.height)
            Brand.field(dark)
                .overlay(
                    RadialGradient(
                        colors: [
                            (dark
                                ? Color(red: 0.25, green: 0.55, blue: 0.81)
                                : Color(red: 0.55, green: 0.74, blue: 0.92)).opacity(0.18), .clear,
                        ],
                        center: .topLeading, startRadius: 0, endRadius: size * 0.72)
                )
                .overlay(
                    RadialGradient(
                        colors: [
                            (dark
                                ? Color(red: 0.46, green: 0.42, blue: 0.8)
                                : Color(red: 0.73, green: 0.68, blue: 0.92)).opacity(0.18), .clear,
                        ],
                        center: .bottomTrailing, startRadius: 0, endRadius: size * 0.62))
        }.ignoresSafeArea().allowsHitTesting(false)
    }
}

private struct FloatingSurface: ViewModifier {
    @AppStorage("surface") var surface = Surface.automatic
    @Environment(\.accessibilityReduceTransparency) var reduceTransparency
    @Environment(\.colorSchemeContrast) var contrast
    let radius: CGFloat

    @ViewBuilder func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
        if surface == .solid || reduceTransparency || contrast == .increased {
            content.background(Color(nsColor: .windowBackgroundColor), in: shape)
                .overlay(shape.strokeBorder(.primary.opacity(contrast == .increased ? 0.4 : 0.14)))
        } else if surface == .frosted {
            content.background(.regularMaterial, in: shape)
                .overlay(shape.strokeBorder(.primary.opacity(0.1)))
        } else {
            content.glassEffect(surface == .liquid ? .clear : .regular, in: shape)
        }
    }
}

extension View {
    func floating(_ radius: CGFloat = 26) -> some View { modifier(FloatingSurface(radius: radius)) }
    func card(_ radius: CGFloat = 18) -> some View {
        let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
        return background(Color(nsColor: .controlBackgroundColor).opacity(0.44), in: shape)
            .overlay(shape.strokeBorder(.primary.opacity(0.1)))
            .shadow(color: .black.opacity(0.04), radius: 5, y: 3)
    }
    func brandHeading(_ size: CGFloat = 34) -> some View {
        font(Brand.font(size, .semibold)).tracking(-size * 0.04).accessibilityAddTraits(.isHeader)
    }
}

struct IconButton: View {
    let label: String
    let icon: String
    var size: CGFloat = 16
    let action: () -> Void
    var body: some View {
        Button(action: action) {
            Image(systemName: icon).font(.system(size: size, weight: .medium))
                .frame(width: 30, height: 30).contentShape(Rectangle())
        }.buttonStyle(.borderless).foregroundStyle(.primary).accessibilityLabel(label).help(label)
    }
}

struct ActionStyle: ButtonStyle {
    var selected = false
    func makeBody(configuration: Configuration) -> some View {
        RowContent(configuration: configuration, selected: selected)
    }

    private struct RowContent: View {
        let configuration: ButtonStyleConfiguration
        let selected: Bool
        @State private var hover = false
        @Environment(\.accessibilityReduceMotion) private var reduceMotion
        @Environment(\.colorSchemeContrast) private var contrast
        var body: some View {
            configuration.label.contentShape(Rectangle())
                .background {
                    let shape = RoundedRectangle(cornerRadius: 10, style: .continuous)
                    shape.fill(Color.accentColor.opacity(selected ? 0.17 : 0))
                        .overlay(shape.fill(.primary.opacity(configuration.isPressed ? 0.12 : hover ? 0.06 : 0)))
                        .overlay(shape.strokeBorder(.tint.opacity(selected && contrast == .increased ? 0.85 : 0)))
                        .animation(reduceMotion ? nil : .easeOut(duration: 0.12), value: hover)
                        .animation(reduceMotion ? nil : .easeOut(duration: 0.09), value: configuration.isPressed)
                        .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: selected)
                        .allowsHitTesting(false)
                }
                .onHover { if hover != $0 { hover = $0 } }
        }
    }
}
