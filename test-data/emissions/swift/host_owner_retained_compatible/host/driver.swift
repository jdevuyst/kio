import History
struct TypesProvider: HistoryCapabilities.Types.Host {
    typealias Root = Host
    typealias H = String
}
struct OldProvider: HistoryCapabilities.ApiChild.Host {
    typealias Root = Host
}
struct NewProvider: HistoryCapabilities.Api.Child.Host {
    typealias Root = Host
    func ping() {}
}
struct Host: HistoryHost {
    typealias TypesProvider = TypesProviderImpl
    var apiChild: OldProvider { fatalError("retained-only provider was acquired") }
    var apiChild_: NewProvider { NewProvider() }
}
typealias TypesProviderImpl = TypesProvider
_ = History.create(host: Host())
print("compatible retained owner kept")
