import Probe

struct Provider: ProbeCapabilities.Api.Host {
    typealias Root = Host
    let name: String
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

let a = Probe.create(host: Host(api: Provider(name: "A"))).api
let saved = a.capture()
let b = Probe.create(host: Host(api: Provider(name: "B"))).api
b.deliver(saved)
a.deliver(b.capture())
b.deliver(saved)
let chain = b.relay(saved)
let c = Probe.create(host: Host(api: Provider(name: "C"))).api
c.deliver(chain)
a.deliver(chain)
b.deliver(c.relay(a.relay(chain)))
b.resume(saved)
print()
