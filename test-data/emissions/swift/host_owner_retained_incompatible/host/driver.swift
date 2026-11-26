import History
struct TypesProvider: HistoryCapabilities.Types.Host {
    typealias Root = Host
    typealias H = Int32
}
struct NewProvider: HistoryCapabilities.Api.Child.Host {
    typealias Root = Host
    func ping() {}
}
struct Host: HistoryHost {
    typealias TypesProvider = TypesProviderImpl
    var apiChild: NewProvider { NewProvider() }
}
typealias TypesProviderImpl = TypesProvider
_ = History.create(host: Host())
print("incompatible retained owner omitted")
