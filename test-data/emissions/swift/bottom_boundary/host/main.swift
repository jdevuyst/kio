import Foundation
import Terminal

struct Client: TerminalHost, TerminalCapabilities.Api.Host {
    typealias Root = Client
    var api: Client { self }
    func before() { print("before") }
    func stop() -> Never {
        print("stop")
        exit(37)
    }
    func recover<A>(_ first: A, _ value: Never) -> A {
        switch value { default: fatalError("impossible") }
    }
    #if SHIFTED
    func staged<A>(_ first: KioUnit, _ empty: A) -> A { empty }
    #else
    func staged<A>(_ first: A, _ empty: Never) -> A {
        switch empty { default: fatalError("impossible") }
    }
    #endif
}

let calls = Terminal.create(host: Client()).api
let _: (Never) -> Never = calls.forward
let _: (Never) -> KioUnit = calls.fromNever
let _: (KioUnit, Never) -> Never = calls.afterUnit
let _: (String, Never) -> Never = calls.afterStage
let _: (Never) -> String = calls.stagedLater("held")
precondition(calls.identity("value") == "value")
precondition(calls.identity(KioUnit()) == KioUnit())
let _: (Product<KioUnit, Never>, Never) -> Never = calls.grouped
let _: () -> KioUnit = calls.stopNow
let _: (@escaping (KioUnit) -> Never) -> Never = calls.invoke
precondition(calls.keep() == KioUnit())
guard case ._0 = calls.keepLeft(._0(KioUnit())) else { fatalError("missing left value") }

let recover: (Product<KioUnit, Never>) -> KioUnit = calls.recoverLater()
switch CommandLine.arguments.dropFirst().first {
case "direct":
    _ = calls.recoverNow()
case "callback":
    _ = calls.recoverUsing(recover)
case "staged":
    _ = calls.stagedNow()
default:
    print("ok")
}
