import Probe

struct Provider: ProbeCapabilities.Api.Host {
    typealias Root = Host
    let name: String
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
print()
