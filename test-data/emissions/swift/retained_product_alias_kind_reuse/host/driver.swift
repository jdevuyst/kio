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
let row = Archive.Package<Host>.Records.Former(name: "Ada", email: "ada@example.test")
precondition(row.name == "Ada" && row.email == "ada@example.test")
let current = Archive.Package<Host>.Records.Former_("new")
precondition(current.value == "new")
print("retained alias and a later nominal at the same source path stay distinct")
