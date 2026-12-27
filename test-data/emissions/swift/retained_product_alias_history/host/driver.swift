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
typealias Atoms = Archive.Package<Host>.Atoms
let contact = Archive.Package<Host>.Records.Current(tuple: (Atoms.Name("Ada"), "desk", "work"))
let (name, first, second) = contact.asTuple3()
precondition(name.value == contact.name && first == "desk" && second == "work")
let email = Atoms.Email("ada@example.test")
precondition(email.value == "ada@example.test")

#if LEGACY
let row = Archive.Package<Host>.Records.Former(name: "Ada", email: "ada@example.test")
precondition(row.name == "Ada" && row.email == "ada@example.test")
let previous = Product(tuple: (name, email, first, second))
let (oldName, oldEmail, _, _) = previous.asTuple4()
precondition(oldName.value == row.name && oldEmail.value == email.value)
#endif
print("compatible retired row alias remains constructible with live field members")
