import ExportNs_M_foo
final class Trace { var calls = 0 }
struct Provider: ExportNs_M_fooCapabilities.FooCapabilities.Host {
    typealias Root = Host
    let trace: Trace
    func ping() { trace.calls += 1 }
}
struct Host: ExportNs_M_fooHost {
    let trace: Trace
    var fooCapabilities: Provider { Provider(trace: trace) }
}
let trace = Trace()
let package = ExportNs_M_foo.create(host: Host(trace: trace))
package.fooCapabilities.run()
precondition(trace.calls == 1)
print("support collision ok")
