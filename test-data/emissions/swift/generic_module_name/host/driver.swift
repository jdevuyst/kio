import H
struct Host: HHost {}
let pkg = H.create(host: Host())
let namespace: H.Package<Host>.History = pkg.history
_ = namespace.value()
print("generic module ok")
