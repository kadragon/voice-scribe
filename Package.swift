// swift-tools-version: 5.10
import PackageDescription

let package = Package(
    name: "VoiceScribe",
    platforms: [.macOS("15.0")],
    products: [.library(name: "VoiceScribe", type: .dynamic, targets: ["VoiceScribe"])],
    dependencies: [
        .package(url: "https://github.com/sparkle-project/Sparkle.git", exact: "2.11.1")
    ],
    targets: [
        .target(name: "ScribeCore"),
        .target(name: "VoiceScribe", dependencies: ["ScribeCore", "Sparkle"]),
        .executableTarget(name: "Probe", dependencies: ["ScribeCore"]),
        .testTarget(name: "VoiceScribeTests", dependencies: ["ScribeCore","VoiceScribe"])
    ]
)
