import App

struct InvalidProvider: AppCapabilities.Api.Host {
    typealias Root = InvalidHost
    typealias Live = String
    typealias Swift = Int
    typealias KioUnit = Int
    typealias Retired = Int
    typealias Unknown = App.KioUnit
    func open() -> String { "bad" }
}
struct InvalidHost: AppHost {
    var api: InvalidProvider { InvalidProvider() }
}
