import ContactProbe

struct Provider: ContactProbeCapabilities.Api.Host {
    typealias Root = Host
    typealias Text = Swift.String
}
struct Host: ContactProbeHost {
    typealias ApiProvider = Provider
}

let pkg = ContactProbe.create(host: Host())
let token = "captured"
typealias Api = ContactProbe.Package<Host>.Api
let transform = Api.Transform { "\($0)-\(token)" }
let row = Api.Rule(transform: transform.value, label: "rule")
let kept = pkg.api.keep(row)
precondition(kept.transform("value") == "value-captured")
precondition(kept.label == "rule")
print("Swift named rows preserve escaping closure fields")
