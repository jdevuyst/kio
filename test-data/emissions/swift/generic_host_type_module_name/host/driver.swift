import H
struct HistoryProvider: HCapabilities.History.Host {
    typealias Root = Host
    typealias H = String
    func echo(_ value: String) -> String { value }
}
struct Host: HHost { var history: HistoryProvider { HistoryProvider() } }
let pkg = H.create(host: Host())
precondition(pkg.history.run("kept") == "kept")
print("generic host type module ok")
