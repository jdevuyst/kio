import History
final class Trace { var events: [String] = [] }
struct OldProvider: HistoryCapabilities.ApiChild.Host {
    typealias Root = Host
    func ping() {}
}
struct NewProvider: HistoryCapabilities.Api.Child.Host {
    typealias Root = Host
    func ping() {}
}
struct Host: HistoryHost {
    let trace: Trace
    var apiChild: OldProvider { trace.events.append("old"); return OldProvider() }
    var apiChild_: NewProvider { trace.events.append("new"); return NewProvider() }
}
let trace = Trace()
_ = History.create(host: Host(trace: trace))
precondition(trace.events == ["new", "old"])
print("history owners ok")
