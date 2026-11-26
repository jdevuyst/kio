import Package
struct Host: PackageHost {}
let pkg = Package.create(host: Host())
let namespace: Package.Package_<Host>.History = pkg.history
_ = namespace.value()
print("package module ok")
