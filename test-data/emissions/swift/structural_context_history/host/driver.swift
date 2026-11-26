import Collision
struct Host: CollisionHost {
    var api: Provider { Provider() }
}
struct Provider: CollisionCapabilities.Api.Host {
    typealias Root = Host
    typealias Number = Int32
    func read() -> Api.ReadResult { ._0(97) }
    func archive(_ value: Api.ArchiveValue) -> Api.ArchiveResult { value }
}
typealias Api = Collision.Package<Host>.Api
let row: Api.ReadResult_ = Product(_0: 19, _1: 23)
let restored = Host().api.archive(row)
precondition(restored._0 + restored._1 == 42)
switch Collision.create(host: Host()).api.dispatch() {
case ._0(let n): precondition(n == 97)
case ._1: preconditionFailure("wrong choice")
}
print("sealed context retained")
