import Probe

final class Ticket {
    let number: Int
    init(_ number: Int) { self.number = number }
}

final class Provider: ProbeCapabilities.Api.Host {
    typealias Root = Host
    typealias Token = Ticket
    let name: String
    init(name: String) { self.name = name }
    func blocked(_ value: Ticket, _ never: Never) -> Ticket {
        switch never { default: fatalError("impossible") }
    }
    func normal(_ value: Ticket, _ next: Ticket) -> Ticket {
        precondition(next.number == 23)
        return value
    }
    func decorate<A>(_ callback: @escaping (A) -> A) -> (A) -> A {
        print(name, terminator: "")
        return { value in
            print("(", terminator: "")
            let result = callback(value)
            print(")", terminator: "")
            return result
        }
    }
    func touch() { print(name, terminator: "") }
}

struct Host: ProbeHost {
    let api: Provider
}

final class Lifetime {
    weak var owner: Provider?
    weak var value: Ticket?

    func bind<Input>(_ operation: (Probe.Package<Host>.Api, Ticket) -> (Input) -> Ticket) -> (Input) -> Ticket {
        let provider = Provider(name: "bound")
        let token = Ticket(17)
        owner = provider
        value = token
        return operation(Probe.create(host: Host(api: provider)).api, token)
    }

    func checkBlocked() {
        let callback = bind { $0.bindBlocked($1) }
        withExtendedLifetime(callback) {
            precondition(owner != nil && value != nil)
        }
    }

    func checkNormal() {
        let callback = bind { $0.bindNormal($1) }
        precondition(owner != nil && value != nil)
        precondition(callback(Ticket(23)).number == 17)
    }
}

let lifetime = Lifetime()
lifetime.checkNormal()
precondition(lifetime.owner == nil && lifetime.value == nil)
lifetime.checkBlocked()
precondition(lifetime.owner == nil && lifetime.value == nil)

let a = Probe.create(host: Host(api: Provider(name: "A"))).api
let saved = a.capture()
let b = Probe.create(host: Host(api: Provider(name: "B"))).api
_ = b.deliver(saved)
_ = a.deliver(b.capture())
_ = b.deliver(saved)
let chain = b.relay(saved)
let c = Probe.create(host: Host(api: Provider(name: "C"))).api
_ = c.deliver(chain)
_ = a.deliver(chain)
_ = b.deliver(c.relay(a.relay(chain)))
_ = b.resume(saved)
print()
