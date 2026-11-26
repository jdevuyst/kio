import Alpha
import Beta
final class Trace { var calls: [String] = [] }
struct ApiProvider: AlphaCapabilities.Api.Host, BetaCapabilities.Api.Host {
    typealias Root = Host
    let label: String
    let trace: Trace
    func alpha() { trace.calls.append(label + ":alpha") }
    func beta() { trace.calls.append(label + ":beta") }
}
struct Host: AlphaHost, BetaHost {
    let label: String
    let trace: Trace
    var api: ApiProvider { ApiProvider(label: label, trace: trace) }
}
let trace = Trace()
_ = Alpha.create(host: Host(label: "alpha", trace: trace)).api.run()
_ = Beta.create(host: Host(label: "beta", trace: trace)).api.run()
precondition(trace.calls == ["alpha:alpha", "beta:beta"], "package dispatch mismatch")
print("two native packages ok")
