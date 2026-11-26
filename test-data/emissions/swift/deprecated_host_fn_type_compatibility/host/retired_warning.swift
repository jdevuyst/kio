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
typealias OldProvider = KioDefaultProvider_retired<LiveHost>
