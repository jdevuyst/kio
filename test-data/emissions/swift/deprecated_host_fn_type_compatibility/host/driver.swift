import App

struct LiveProvider: AppCapabilities.Api.Host {
    typealias Root = LiveOnlyHost
    typealias Live = String
    typealias Swift = Int
    typealias KioUnit = Int
    func open() -> String { "live" }
}

struct LiveOnlyHost: AppHost {
    var api: LiveProvider { LiveProvider() }
    var retired: KioDefaultProvider_retired<LiveOnlyHost> {
        fatalError("retained-only providers must not be acquired")
    }
}

struct LegacyText: ExpressibleByStringLiteral, Equatable {
    typealias StringLiteralType = String
    let value: String

    init(stringLiteral value: String) {
        self.value = value
    }
}

struct LegacyProvider: AppCapabilities.Api.Host {
    typealias Root = UnchangedOldHost
    typealias Live = String
    typealias Swift = Int
    typealias KioUnit = Int
    func open() -> String { "legacy" }
    func archived(_ value: LegacyText) -> LegacyText { value }
    func archivedEmpty() {}
    func archivedPair(_ unit: App.KioUnit, _ value: LegacyText) -> LegacyText { value }
    func archivedStep(_ value: LegacyText) -> LegacyText { value }
}

struct UnchangedOldHost: AppHost {
    var api: LegacyProvider { LegacyProvider() }
}

func assertCurrentDefault<H: AppHost>(_: H.Type)
where H.ApiProvider.Retired == String, H.ApiProvider.Unknown == KioUnit {}

func assertLegacyWitnessInference<H: AppHost>(_: H.Type)
where H.ApiProvider.Retired == LegacyText, H.ApiProvider.Unknown == KioUnit {}

assertCurrentDefault(LiveOnlyHost.self)
assertLegacyWitnessInference(UnchangedOldHost.self)

// Call through the protocol so an extra overload cannot mask a changed requirement.
func checkArchivedCalls<P: AppCapabilities.Api.Host>(_ provider: P) where P.Retired == LegacyText {
    provider.archivedEmpty()
    precondition(provider.archivedPair(KioUnit(), "pair") == "pair")
    precondition(provider.archivedStep("step") == "step")
}
checkArchivedCalls(LegacyProvider())

let current = App.create(host: LiveOnlyHost())
precondition(current.api.echo("current") == "current")

let legacy = App.create(host: UnchangedOldHost())
precondition(legacy.api.echo("old host") == "old host")

print("deprecated Swift host history")
