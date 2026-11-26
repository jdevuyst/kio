import Archive

struct AtomsProvider: ArchiveCapabilities.Atoms.Host {
    typealias Root = Host
    typealias Text = String
}
struct Host: ArchiveHost {
    typealias AtomsProvider = TextProvider
}
typealias TextProvider = AtomsProvider

let pkg = Archive.create(host: Host())
_ = pkg.api.ready()
_ = pkg.records.former.ping()
let row = Archive.Package<Host>.Records.Former(name: "Ada", email: "ada@example.test")
precondition(row.name == "Ada" && row.email == "ada@example.test")
print("compatible retired row alias remains constructible with live field members")
