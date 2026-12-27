import History

struct Types: HistoryCapabilities.Types.Host {
    typealias Root = App
    typealias H = String
}

struct Current: HistoryCapabilities.Api.Child.Host {
    typealias Root = App
    #if !MISSING_PING
    func ping() {}
    #endif
}

final class App: HistoryHost {
    typealias TypesProvider = Types
    private(set) var reads = 0

    var apiChild_: Current {
        reads += 1
        return Current()
    }
}

let app = App()
_ = History.create(host: app)
precondition(app.reads == 1)
