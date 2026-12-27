// swift-tools-version: 6.0
import PackageDescription
let package = Package(
    name: "Host",
    dependencies: [.package(path: "Deps/alpha"), .package(path: "Deps/beta")],
    targets: [
        .executableTarget(
            name: "Host",
            dependencies: [
                .product(name: "Alpha", package: "alpha"),
                .product(name: "BetaKit", package: "beta"),
            ]
        )
    ]
)
