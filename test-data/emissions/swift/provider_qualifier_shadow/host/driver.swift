import History
struct ApiProvider: HistoryCapabilities.Api.Host {
    typealias Root = Host
    func pair(_ value: History.Product<History.KioUnit, History.KioUnit>) -> History.Product<History.KioUnit, History.KioUnit> { value }
}
struct HistoryProvider: HistoryCapabilities.Api.History.Host { typealias Root = Host; func ping() {} }
struct ProductProvider: HistoryCapabilities.Api.Product.Host { typealias Root = Host; func ping() {} }
struct SwiftProvider: HistoryCapabilities.Api.Swift.Host { typealias Root = Host; func ping() {} }
struct Host: HistoryHost {
    var api: ApiProvider { ApiProvider() }
    var apiHistory: HistoryProvider { HistoryProvider() }
    var apiProduct: ProductProvider { ProductProvider() }
    var apiSwift: SwiftProvider { SwiftProvider() }
}
let pkg = History.create(host: Host())
_ = pkg.api.run(Product(head: KioUnit(), tail: KioUnit()))
print("provider qualifier ok")
