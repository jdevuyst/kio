import KioType_0
struct Host: KioType_0Host, KioType_0Capabilities.History.Host {
    typealias Root = Host
    var history: Self { self }

    func echo<Value>(_ value: Value) -> Value { value }
}
let pkg = KioType_0.create(host: Host())
precondition(pkg.history.identity("kept") == "kept")
precondition(pkg.history.relay(61) == 61)
precondition(pkg.history.last("ignored", 97) == 97)
precondition(pkg.history.keepAny(false) == false)
_ = pkg.history.discard(asKioType0: Swift.Int.self)
print("generic callable module ok")
