import ProviderProbe

final class State {
    let label: String
    var events: [String] = []
    init(_ label: String) { self.label = label }
}
final class ApiProvider: ProviderProbeCapabilities.Api.Host {
    typealias Root = Host
    typealias Number = Int32
    let state: State
    init(state: State) { self.state = state }
    func step(_ value: Int32) -> Int32 { state.events.append("\(state.label):api"); return value + 1 }
    func echo<T>(_ value: T) -> T { state.events.append("\(state.label):echo"); return value }
    func hostCallback() -> (Int32) -> Int32 { let state = state; return { value in state.events.append("\(state.label):host-callback"); return value + 100 } }
}
final class ChildProvider: ProviderProbeCapabilities.Api.Child.Host {
    typealias Root = Host
    let state: State
    init(state: State) { self.state = state }
    func step(_ value: Int32) -> Int32 { state.events.append("\(state.label):child"); return value + 10 }
}
final class ExtraProvider: ProviderProbeCapabilities.ApiChild.Host {
    typealias Root = Host
    let state: State
    init(state: State) { self.state = state }
    func step(_ value: Int32) -> Int32 { state.events.append("\(state.label):extra"); return value + 20 }
}
struct DefsTypes: ProviderProbeCapabilities.Defs.Host {
    typealias Root = Host
    typealias Flag = Bool
}
final class Host: ProviderProbeHost {
    typealias DefsProvider = DefsTypes
    let state: State
    init(state: State) { self.state = state }
    var api: ApiProvider { state.events.append("\(state.label):get-api"); return .init(state: state) }
    var apiChild: ChildProvider { state.events.append("\(state.label):get-child"); return .init(state: state) }
    var apiChild_: ExtraProvider { state.events.append("\(state.label):get-extra"); return .init(state: state) }
}

let left = State("left")
let right = State("right")
let first = ProviderProbe.create(host: Host(state: left))
let second = ProviderProbe.create(host: Host(state: right))
let callback = first.api.later()
let hostCallback = first.api.hostLater()
precondition(first.api.relay("hello") == "hello")
precondition(first.api.drive(1) == 2)
precondition(second.api.drive(2) == 3)
let child: ProviderProbe.Package<Host>.Api.Child = first.api.child
precondition(child.drive(2) == 12)
precondition(first.apiChild.drive(2) == 22)
precondition(callback(4) == 5)
precondition(hostCallback(5) == 105)
precondition(left.events == ["left:get-api", "left:get-child", "left:get-extra", "left:echo", "left:api", "left:child", "left:extra", "left:api", "left:host-callback"])
precondition(right.events == ["right:get-api", "right:get-child", "right:get-extra", "right:api"])
// Keep only weak observations across the boundary where the last owner goes away.
final class Lifetime {
    weak var package: ProviderProbe.Package<Host>?
    weak var host: Host?
    weak var state: State?

    func open() -> ProviderProbe.Package<Host> {
        let app = Host(state: State("owned"))
        let result = ProviderProbe.create(host: app)
        package = result
        host = app
        state = app.state
        return result
    }

    func checkReleased() {
        precondition(package == nil && host == nil && state == nil, "generated Swift retained its host")
    }
}

func usePackage(_ lifetime: Lifetime) {
    let package = lifetime.open()
    precondition(package.api.drive(1) == 2)
}

func detachedChild(_ lifetime: Lifetime) -> ProviderProbe.Package<Host>.Api.Child {
    lifetime.open().api.child
}

func useChild(_ lifetime: Lifetime) {
    let module = detachedChild(lifetime)
    precondition(module.drive(2) == 12)
    withExtendedLifetime(module) {
        precondition(lifetime.host != nil, "a detached module lost its host")
        precondition(lifetime.state?.events.last == "owned:child")
    }
}

func detachedCallback(_ lifetime: Lifetime) -> (Int32) -> Int32 {
    lifetime.open().api.later()
}

func useCallback(_ lifetime: Lifetime) {
    let call = detachedCallback(lifetime)
    precondition(call(4) == 5)
    withExtendedLifetime(call) {
        precondition(lifetime.state?.events.last == "owned:api")
    }
}

let lifetime = Lifetime()
usePackage(lifetime)
lifetime.checkReleased()
useChild(lifetime)
lifetime.checkReleased()
useCallback(lifetime)
lifetime.checkReleased()
print("captured providers ok")
