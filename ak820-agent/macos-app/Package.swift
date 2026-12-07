// swift-tools-version:6.0
// AK820 Agent.app's window (plans/MAC-APP-PLAN.md). Built by
// scripts/build-macos-app.sh, which assembles the bundle around the Rust agent.
import PackageDescription

let package = Package(
    name: "AK820Agent",
    platforms: [.macOS(.v15)],
    targets: [
        .executableTarget(
            name: "AK820Agent",
            path: "Sources/AK820Agent",
            swiftSettings: [.swiftLanguageMode(.v5)]
        ),
    ]
)
