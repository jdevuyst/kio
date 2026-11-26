import Contextual

struct ApiProvider: ContextualCapabilities.Api.Host {
    typealias Root = Host
    typealias Type__ = String
    typealias Type_ = Int
    typealias Protocol__ = String
    typealias Protocol_ = Int
    typealias `Self` = Int32
    typealias `Any` = Bool
    typealias Swift = Int
    typealias Equatable = Int
    typealias ExpressibleByIntegerLiteral = Int
    typealias ContextualHost__ = Int
    typealias ContextualHost_ = Int
    typealias Root__ = Int
    typealias Root_ = Int
    func echoType(_ value: String) -> String { value }
    func echoSelf(_ value: Int32) -> Int32 { value }
    func echoAny(_ value: Bool) -> Bool { value }
    func echoProtocol(_ value: String) -> String { value }
}
struct Host: ContextualHost {
    var api: ApiProvider { ApiProvider() }
}
let package = Contextual.create(host: Host())
precondition(package.api.text("hello") == "hello")
precondition(package.api.number(42) == 42)
precondition(package.api.flag(true))
precondition(package.api.protocolText("protocol") == "protocol")
print("contextual host types ok")
