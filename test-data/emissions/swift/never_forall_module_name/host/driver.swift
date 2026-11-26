import Never
struct HistoryProvider: NeverCapabilities.History.Host {
    typealias Root = Host
    func bottom<A>(_ value: A) -> Swift.Never { Swift.fatalError("unused") }
}
struct Host: NeverHost { var history: HistoryProvider { HistoryProvider() } }
let pkg = Never::create(host: Host())
_ = pkg.history.obtain()
print("never forall ok")
