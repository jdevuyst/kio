import App
struct LiveProvider: AppCapabilities.Api.Host {
    typealias Root = LiveHost
    typealias Live = String
    typealias Swift = Int
    typealias KioUnit = Int
    func open() -> String { "live" }
}
struct LiveHost: AppHost {
    var api: LiveProvider { LiveProvider() }
}

// LiveHost selects LiveProvider. Its role constraints do not apply to this provider.
struct AlternateProvider: AppCapabilities.Api.Host {
    typealias Root = LiveHost
    typealias Live = String
    typealias Swift = Int
    typealias KioUnit = Int
    typealias Retired = Int
    func open() -> String { "alternate" }
}

let package = App.create(host: LiveHost())
