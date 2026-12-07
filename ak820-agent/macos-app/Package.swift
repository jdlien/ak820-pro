// swift-tools-version:6.0
// AK820 Agent.app's window (plans/MAC-APP-PLAN.md). Built by
// scripts/build-macos-app.sh, which assembles the bundle around the Rust agent.
import PackageDescription

let package = Package(
    name: "AK820Agent",
    platforms: [.macOS(.v15)],
    dependencies: [
        // Sparkle 2, the Mac updater (plans/MAC-APP-PLAN.md). A binary
        // XCFramework: `swift build` links it but doesn't embed it, so
        // scripts/build-macos-app.sh copies it into Contents/Frameworks, and
        // the rpath below lets the app find it there.
        .package(url: "https://github.com/sparkle-project/Sparkle", from: "2.9.4"),
    ],
    targets: [
        .executableTarget(
            name: "AK820Agent",
            dependencies: [.product(name: "Sparkle", package: "Sparkle")],
            path: "Sources/AK820Agent",
            swiftSettings: [.swiftLanguageMode(.v5)],
            linkerSettings: [.unsafeFlags(["-Xlinker", "-rpath", "-Xlinker", "@executable_path/../Frameworks"])]
        ),
    ]
)
