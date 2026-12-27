import Collision
struct Host: CollisionHost {
    var api: Provider { Provider() }
}
struct Provider: CollisionCapabilities.Api.Host {
    typealias Root = Host
    typealias Number = Int32
    func read() -> Api.ReadResult { ._0(97) }
    func score(_ pair: Api.ScoreArgument1) -> Int32 { pair.head + pair.tail }
    func select(_ callback: Api.SelectArgument1) -> Int32 { 97 }
    func last(_ value: Api.LastValue_) {}
    func archive(_ value: Api.ArchiveValue) -> Api.ArchiveResult { value }
}
typealias Api = Collision.Package<Host>.Api
let row: Api.ReadResult_ = Product(head: 19, tail: 23)
let pair: Api.SelectArgument1_ = row
precondition(Host().api.score(pair) == 42)
let restored = Host().api.archive(row)
precondition(restored.head + restored.tail == 42)
switch Collision.create(host: Host()).api.dispatch() {
case ._0(let n): precondition(n == 97)
case ._1: preconditionFailure("wrong choice")
}
print("sealed context retained")
