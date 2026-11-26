import Foundation
import ProviderProbe

func note(_ message: String) {
    FileHandle.standardError.write(Data((message + "\n").utf8))
}
struct ApiProvider: ProviderProbeCapabilities.Api.Host {
    typealias Root = Host
    typealias Number = Int32
    func step(_ value: Int32) -> Int32 { value }
    func echo<T>(_ value: T) -> T { value }
    func hostCallback() -> (Int32) -> Int32 { { $0 } }
}
struct ChildProvider: ProviderProbeCapabilities.Api.Child.Host {
    typealias Root = Host
    func step(_ value: Int32) -> Int32 { value }
}
struct ExtraProvider: ProviderProbeCapabilities.ApiChild.Host {
    typealias Root = Host
    func step(_ value: Int32) -> Int32 { value }
}
struct DefsTypes: ProviderProbeCapabilities.Defs.Host {
    typealias Root = Host
    typealias Flag = Bool
}
struct Host: ProviderProbeHost {
    typealias DefsProvider = DefsTypes
    var api: ApiProvider { note("first provider"); return ApiProvider() }
    var apiChild: ChildProvider { note("failing provider"); fatalError("expected acquisition failure") }
    var apiChild_: ExtraProvider { note("unexpected later provider"); return ExtraProvider() }
}
_ = ProviderProbe.create(host: Host())
